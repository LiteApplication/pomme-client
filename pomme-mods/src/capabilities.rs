use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use wasmtime::StoreContextMut;
use wasmtime::component::{ComponentType, Lift, Linker, Lower, Resource};
use wasmtime_wasi::p2::bindings::sockets::ip_name_lookup::Host as HostIpNameLookup;
use wasmtime_wasi::p2::bindings::sockets::network::{
    ErrorCode as NetworkError, IpAddressFamily, Network,
};
use wasmtime_wasi::p2::bindings::sockets::tcp::{HostTcpSocket, ShutdownType, TcpSocket};
use wasmtime_wasi::p2::bindings::sockets::tcp_create_socket::Host as HostTcpCreateSocket;
use wasmtime_wasi::p2::bindings::{sockets, sync};
use wasmtime_wasi::sockets::{SocketAddrUse, WasiSockets, WasiSocketsView};

use crate::devices::{AudioInput, PickKind, Playback, SharedDevices, VideoInput};
use crate::gate::ModGate;
use crate::host::{ModState, interface};
use crate::manifest::Capability;

const MIN_SAMPLE_RATE: u32 = 8_000;
const MAX_SAMPLE_RATE: u32 = 48_000;
const MAX_SOURCES: usize = 16;
const MAX_PUSH_SAMPLES: usize = 96_000;
const MAX_READ_SAMPLES: u32 = 96_000;

/// Why a capability call did not do what the mod asked. `Denied` means the
/// player has not allowed it (yet): the request is queued for the player, and
/// the mod asks again later.
#[derive(ComponentType, Lift, Lower, Debug, Clone, Copy, PartialEq, Eq)]
#[component(enum)]
#[repr(u8)]
pub(crate) enum CapError {
    #[component(name = "denied")]
    Denied,
    #[component(name = "unavailable")]
    Unavailable,
    #[component(name = "invalid")]
    Invalid,
    #[component(name = "limit")]
    Limit,
}

type CapResult<T> = Result<T, CapError>;

#[derive(ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct WireAudioFormat {
    #[component(name = "sample-rate")]
    sample_rate: u32,
    channels: u32,
}

#[derive(ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct WireVideoFormat {
    width: u32,
    height: u32,
    fps: u32,
}

#[derive(ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct WireFrame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[derive(ComponentType, Lift, Lower)]
#[component(variant)]
enum WirePickStatus {
    #[component(name = "idle")]
    Idle,
    #[component(name = "waiting")]
    Waiting,
    #[component(name = "cancelled")]
    Cancelled,
    #[component(name = "picked")]
    Picked(String),
}

/// What a mod holds of each capability: its open sound sources, its capture
/// streams and its pending file pick. Every call checks the gate first.
pub(crate) struct ModCaps {
    gate: ModGate,
    devices: SharedDevices,
    playback: Playback,
    mod_id: String,
    mod_name: String,
    sources: HashMap<u32, u64>,
    next_handle: u32,
    audio_in: Option<Box<dyn AudioInput>>,
    video_in: Option<Box<dyn VideoInput>>,
    pick: Option<Receiver<Option<PathBuf>>>,
    tcp_sockets: BTreeSet<u32>,
}

pub(crate) enum PickPoll {
    Idle,
    Waiting,
    Cancelled,
    Picked(PathBuf),
}

impl ModCaps {
    pub(crate) fn new(
        gate: ModGate,
        devices: SharedDevices,
        playback: Playback,
        mod_id: &str,
        mod_name: &str,
    ) -> Self {
        Self {
            gate,
            devices,
            playback,
            mod_id: mod_id.to_owned(),
            mod_name: mod_name.to_owned(),
            sources: HashMap::new(),
            next_handle: 0,
            audio_in: None,
            video_in: None,
            pick: None,
            tcp_sockets: BTreeSet::new(),
        }
    }

    fn require(&self, capability: Capability) -> CapResult<()> {
        if self.gate.allows(capability) {
            Ok(())
        } else {
            Err(CapError::Denied)
        }
    }

    pub(crate) fn lookup_allowed(&self, name: &str) -> bool {
        self.gate.lookup_allowed(name)
    }

    pub(crate) fn server_addresses(&self) -> CapResult<Vec<String>> {
        if !self.gate.declares(Capability::NetworkServer) {
            return Err(CapError::Denied);
        }
        let addresses = self.gate.server_addresses().ok_or(CapError::Unavailable)?;
        self.require(Capability::NetworkServer)?;
        Ok(addresses.iter().map(IpAddr::to_string).collect())
    }

    pub(crate) fn open_source(&mut self, sample_rate: u32) -> CapResult<u32> {
        self.require(Capability::AudioPlayback)?;
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(CapError::Invalid);
        }
        if self.sources.len() >= MAX_SOURCES {
            return Err(CapError::Limit);
        }
        self.next_handle += 1;
        let source = self.playback.open(&self.mod_id, sample_rate);
        self.sources.insert(self.next_handle, source);
        Ok(self.next_handle)
    }

    fn source(&self, handle: u32) -> CapResult<u64> {
        self.sources.get(&handle).copied().ok_or(CapError::Invalid)
    }

    pub(crate) fn move_source(&self, handle: u32, position: [f64; 3]) -> CapResult<()> {
        self.require(Capability::AudioPlayback)?;
        let source = self.source(handle)?;
        if !position.iter().all(|axis| axis.is_finite()) {
            return Err(CapError::Invalid);
        }
        self.playback.position(source, position);
        Ok(())
    }

    pub(crate) fn push_samples(&self, handle: u32, samples: Vec<i16>) -> CapResult<()> {
        self.require(Capability::AudioPlayback)?;
        let source = self.source(handle)?;
        if samples.len() > MAX_PUSH_SAMPLES {
            return Err(CapError::Limit);
        }
        if self.playback.push(source, samples) {
            Ok(())
        } else {
            Err(CapError::Limit)
        }
    }

    pub(crate) fn close_source(&mut self, handle: u32) {
        if let Some(source) = self.sources.remove(&handle) {
            self.playback.close(source);
        }
    }

    pub(crate) fn start_audio(&mut self) -> CapResult<WireAudioFormat> {
        self.require(Capability::AudioCapture)?;
        if self.audio_in.is_none() {
            self.audio_in = Some(
                self.devices
                    .get()
                    .capture
                    .open_audio()
                    .map_err(|_| CapError::Unavailable)?,
            );
        }
        let format = self.audio_in.as_ref().map(|input| input.format());
        format
            .map(|format| WireAudioFormat {
                sample_rate: format.sample_rate,
                channels: format.channels,
            })
            .ok_or(CapError::Unavailable)
    }

    pub(crate) fn read_audio(&mut self, max_samples: u32) -> CapResult<Vec<i16>> {
        self.require(Capability::AudioCapture)?;
        let input = self.audio_in.as_mut().ok_or(CapError::Invalid)?;
        Ok(input.read(max_samples.min(MAX_READ_SAMPLES) as usize))
    }

    pub(crate) fn start_video(&mut self) -> CapResult<WireVideoFormat> {
        self.require(Capability::VideoCapture)?;
        if self.video_in.is_none() {
            self.video_in = Some(
                self.devices
                    .get()
                    .capture
                    .open_video()
                    .map_err(|_| CapError::Unavailable)?,
            );
        }
        let format = self.video_in.as_ref().map(|input| input.format());
        format
            .map(|format| WireVideoFormat {
                width: format.width,
                height: format.height,
                fps: format.fps,
            })
            .ok_or(CapError::Unavailable)
    }

    pub(crate) fn read_video(&mut self) -> CapResult<Option<WireFrame>> {
        self.require(Capability::VideoCapture)?;
        let input = self.video_in.as_mut().ok_or(CapError::Invalid)?;
        Ok(input.read().map(|frame| WireFrame {
            width: frame.width,
            height: frame.height,
            rgba: frame.rgba,
        }))
    }

    pub(crate) fn request_pick(&mut self, kind: PickKind) -> CapResult<()> {
        self.require(Capability::FilesPick)?;
        if self.pick.is_some() {
            return Err(CapError::Limit);
        }
        let (sender, receiver) = mpsc::channel();
        let picker = Arc::clone(&self.devices.get().picker);
        if !picker.available() {
            return Err(CapError::Unavailable);
        }
        let what = match kind {
            PickKind::File => "a file",
            PickKind::Folder => "a folder",
        };
        let title = format!("{} asks you to choose {what}", self.mod_name);
        std::thread::Builder::new()
            .name("Pomme mod file picker".to_owned())
            .spawn(move || {
                let _ = sender.send(picker.pick(&title, kind));
            })
            .map_err(|_| CapError::Unavailable)?;
        self.pick = Some(receiver);
        Ok(())
    }

    pub(crate) fn poll_pick(&mut self) -> PickPoll {
        let Some(receiver) = &self.pick else {
            return PickPoll::Idle;
        };
        match receiver.try_recv() {
            Ok(Some(path)) => {
                self.pick = None;
                PickPoll::Picked(path)
            }
            Ok(None) | Err(TryRecvError::Disconnected) => {
                self.pick = None;
                PickPoll::Cancelled
            }
            Err(TryRecvError::Empty) => PickPoll::Waiting,
        }
    }

    /// Stops what the mod holds of `capability`: its sound sources, its
    /// capture stream, its pending pick. Sockets are not held here; see
    /// `ModHost::set_capability`.
    pub(crate) fn release(&mut self, capability: Capability) {
        match capability {
            Capability::AudioPlayback => {
                for (_, source) in self.sources.drain() {
                    self.playback.close(source);
                }
            }
            Capability::AudioCapture => self.audio_in = None,
            Capability::VideoCapture => self.video_in = None,
            Capability::FilesPick => self.pick = None,
            Capability::NetworkServer | Capability::NetworkHost => {}
        }
    }

    pub(crate) fn release_all(&mut self) {
        for capability in Capability::ALL {
            self.release(capability);
        }
    }
}

impl Drop for ModCaps {
    fn drop(&mut self) {
        self.release_all();
    }
}

fn wrap<T: 'static>(result: CapResult<T>) -> wasmtime::Result<(CapResult<T>,)> {
    Ok((result,))
}

/// Links the interfaces for the capabilities a mod declares. Calls are
/// checked against the live grants, so a grant given after the mod loaded
/// works at once.
pub(crate) fn add_to_linker(
    linker: &mut Linker<ModState>,
    declared: &[Capability],
) -> wasmtime::Result<()> {
    let declares = |capability| declared.contains(&capability);
    if declares(Capability::NetworkServer) {
        linker.instance(&interface("network"))?.func_wrap(
            "server-addresses",
            |store: StoreContextMut<'_, ModState>, (): ()| {
                wrap(store.data().caps.server_addresses())
            },
        )?;
    }
    if declares(Capability::NetworkServer) || declares(Capability::NetworkHost) {
        add_sockets(linker)?;
    }
    if declares(Capability::AudioPlayback) {
        let mut playback = linker.instance(&interface("audio-playback"))?;
        playback.func_wrap(
            "open",
            |mut store: StoreContextMut<'_, ModState>, (rate,): (u32,)| {
                wrap(store.data_mut().caps.open_source(rate))
            },
        )?;
        playback.func_wrap(
            "set-position",
            |store: StoreContextMut<'_, ModState>, (source, x, y, z): (u32, f64, f64, f64)| {
                wrap(store.data().caps.move_source(source, [x, y, z]))
            },
        )?;
        playback.func_wrap(
            "push",
            |store: StoreContextMut<'_, ModState>, (source, samples): (u32, Vec<i16>)| {
                wrap(store.data().caps.push_samples(source, samples))
            },
        )?;
        playback.func_wrap(
            "close",
            |mut store: StoreContextMut<'_, ModState>, (source,): (u32,)| {
                store.data_mut().caps.close_source(source);
                Ok(())
            },
        )?;
    }
    if declares(Capability::AudioCapture) {
        let mut capture = linker.instance(&interface("audio-capture"))?;
        capture.func_wrap(
            "start",
            |mut store: StoreContextMut<'_, ModState>, (): ()| {
                wrap(store.data_mut().caps.start_audio())
            },
        )?;
        capture.func_wrap(
            "read",
            |mut store: StoreContextMut<'_, ModState>, (max,): (u32,)| {
                wrap(store.data_mut().caps.read_audio(max))
            },
        )?;
        capture.func_wrap(
            "stop",
            |mut store: StoreContextMut<'_, ModState>, (): ()| {
                store.data_mut().caps.release(Capability::AudioCapture);
                Ok(())
            },
        )?;
    }
    if declares(Capability::VideoCapture) {
        let mut capture = linker.instance(&interface("video-capture"))?;
        capture.func_wrap(
            "start",
            |mut store: StoreContextMut<'_, ModState>, (): ()| {
                wrap(store.data_mut().caps.start_video())
            },
        )?;
        capture.func_wrap(
            "read",
            |mut store: StoreContextMut<'_, ModState>, (): ()| {
                wrap(store.data_mut().caps.read_video())
            },
        )?;
        capture.func_wrap(
            "stop",
            |mut store: StoreContextMut<'_, ModState>, (): ()| {
                store.data_mut().caps.release(Capability::VideoCapture);
                Ok(())
            },
        )?;
    }
    if declares(Capability::FilesPick) {
        let mut files = linker.instance(&interface("files-pick"))?;
        files.func_wrap(
            "request",
            |mut store: StoreContextMut<'_, ModState>, (kind,): (PickKind,)| {
                wrap(store.data_mut().caps.request_pick(kind))
            },
        )?;
        files.func_wrap(
            "poll",
            |mut store: StoreContextMut<'_, ModState>, (): ()| {
                Ok((match store.data_mut().poll_pick() {
                    PickPoll::Idle => WirePickStatus::Idle,
                    PickPoll::Waiting => WirePickStatus::Waiting,
                    PickPoll::Cancelled => WirePickStatus::Cancelled,
                    PickPoll::Picked(path) => {
                        WirePickStatus::Picked(path.to_string_lossy().into_owned())
                    }
                },))
            },
        )?;
    }
    Ok(())
}

fn add_sockets(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let l = linker;
    let options = sync::LinkOptions::default();
    sockets::instance_network::add_to_linker::<ModState, WasiSockets>(l, ModState::sockets)?;
    sockets::network::add_to_linker::<ModState, WasiSockets>(
        l,
        &(&options).into(),
        ModState::sockets,
    )?;
    sockets::tcp_create_socket::add_to_linker::<ModState, WasiSockets>(l, ModState::sockets)?;
    sync::sockets::tcp::add_to_linker::<ModState, WasiSockets>(l, ModState::sockets)?;
    sync::sockets::udp::add_to_linker::<ModState, WasiSockets>(l, ModState::sockets)?;
    sync::sockets::udp_create_socket::add_to_linker::<ModState, WasiSockets>(l, ModState::sockets)?;
    sync::sockets::ip_name_lookup::add_to_linker::<ModState, WasiSockets>(l, ModState::sockets)?;
    guard_name_lookup(l)
}

const IP_NAME_LOOKUP: &str = "wasi:sockets/ip-name-lookup@0.2.12";

/// Puts the player's decision for a name in front of every lookup.
fn guard_name_lookup(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    linker.allow_shadowing(true);
    linker
        .instance(IP_NAME_LOOKUP)?
        .func_wrap("resolve-addresses", resolve_addresses)?;
    linker
        .instance(TCP_CREATE_SOCKET)?
        .func_wrap("create-tcp-socket", create_tcp_socket)?;
    linker.allow_shadowing(false);
    Ok(())
}

const TCP_CREATE_SOCKET: &str = "wasi:sockets/tcp-create-socket@0.2.12";

/// Remembers each TCP socket the mod creates, so taking back a network grant
/// can shut down the connections it no longer covers.
fn create_tcp_socket(
    mut cx: StoreContextMut<'_, ModState>,
    (family,): (IpAddressFamily,),
) -> wasmtime::Result<(Result<Resource<TcpSocket>, NetworkError>,)> {
    let mut view = cx.data_mut().sockets();
    match HostTcpCreateSocket::create_tcp_socket(&mut view, family) {
        Ok(socket) => {
            cx.data_mut().caps.tcp_sockets.insert(socket.rep());
            Ok((Ok(socket),))
        }
        Err(error) => Ok((Err(error.downcast()?),)),
    }
}

impl ModState {
    /// Shuts down the connections to addresses the mod may no longer reach, so
    /// a revoked grant cuts what is already open without a restart. UDP sends
    /// and receives are checked for every datagram.
    pub(crate) fn close_revoked_sockets(&mut self) {
        let gate = self.caps.gate.clone();
        for rep in self.caps.tcp_sockets.clone() {
            let mut view = self.sockets();
            let Ok(remote) = HostTcpSocket::remote_address(&mut view, Resource::new_borrow(rep))
            else {
                continue;
            };
            if !gate.socket_allowed(SocketAddr::from(remote), SocketAddrUse::TcpConnect) {
                let _ = HostTcpSocket::shutdown(
                    &mut view,
                    Resource::new_borrow(rep),
                    ShutdownType::Both,
                );
            }
        }
    }
}

type LookupStream = Resource<sockets::ip_name_lookup::ResolveAddressStream>;

fn resolve_addresses(
    mut cx: StoreContextMut<'_, ModState>,
    (network, name): (Resource<Network>, String),
) -> wasmtime::Result<(Result<LookupStream, NetworkError>,)> {
    if !cx.data().caps.lookup_allowed(&name) {
        return Ok((Err(NetworkError::AccessDenied),));
    }
    let mut view = cx.data_mut().sockets();
    match HostIpNameLookup::resolve_addresses(&mut view, network, name) {
        Ok(stream) => Ok((Ok(stream),)),
        Err(error) => Ok((Err(error.downcast()?),)),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::net::Ipv4Addr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::consent::ConsentRequest;
    use crate::devices::{
        AudioFormat, CaptureBackend, Devices, FilePicker, PlaybackEvent, Unavailable, VideoFormat,
        VideoFrame,
    };
    use crate::gate::{Grants, ServerEndpoint};
    use crate::grants::GrantState;

    #[derive(Default)]
    struct Counts {
        opened: AtomicUsize,
        closed: AtomicUsize,
    }

    struct Mic(Arc<Counts>);

    impl AudioInput for Mic {
        fn format(&self) -> AudioFormat {
            AudioFormat {
                sample_rate: 48_000,
                channels: 1,
            }
        }

        fn read(&mut self, max_samples: usize) -> Vec<i16> {
            vec![7; max_samples.min(4)]
        }
    }

    impl Drop for Mic {
        fn drop(&mut self) {
            self.0.closed.fetch_add(1, Ordering::SeqCst);
        }
    }

    struct Camera;

    impl VideoInput for Camera {
        fn format(&self) -> VideoFormat {
            VideoFormat {
                width: 2,
                height: 1,
                fps: 30,
            }
        }

        fn read(&mut self) -> Option<VideoFrame> {
            Some(VideoFrame {
                width: 2,
                height: 1,
                rgba: vec![255; 8],
            })
        }
    }

    struct Hardware(Arc<Counts>);

    impl CaptureBackend for Hardware {
        fn open_audio(&self) -> Result<Box<dyn AudioInput>, Unavailable> {
            self.0.opened.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Mic(Arc::clone(&self.0))))
        }

        fn open_video(&self) -> Result<Box<dyn VideoInput>, Unavailable> {
            Ok(Box::new(Camera))
        }
    }

    struct Dialog(Option<PathBuf>);

    impl FilePicker for Dialog {
        fn pick(&self, _title: &str, _kind: PickKind) -> Option<PathBuf> {
            self.0.clone()
        }
    }

    struct Fixture {
        caps: ModCaps,
        grants: Grants,
        playback: Playback,
        counts: Arc<Counts>,
    }

    fn fixture(declared: &[Capability], picked: Option<PathBuf>) -> Fixture {
        let grants = Grants::default();
        grants.set_server(Some(ServerEndpoint {
            name: "mc.example.com".to_owned(),
            addresses: vec![Ipv4Addr::new(203, 0, 113, 5).into()],
        }));
        let counts = Arc::new(Counts::default());
        let devices = SharedDevices::default();
        devices.set(Devices {
            capture: Arc::new(Hardware(Arc::clone(&counts))),
            picker: Arc::new(Dialog(picked)),
        });
        let playback = Playback::default();
        let caps = ModCaps::new(
            grants.gate("voice", None, declared, false),
            devices,
            playback.clone(),
            "voice",
            "Voice Chat",
        );
        Fixture {
            caps,
            grants,
            playback,
            counts,
        }
    }

    impl Fixture {
        fn decide(&self, capability: Capability, state: GrantState) {
            self.grants
                .update(|store| store.set_capability("voice", None, capability, Some(state)))
                .unwrap();
        }

        fn asked(&self) -> Vec<(Capability, Option<String>)> {
            self.grants
                .pending()
                .into_iter()
                .map(
                    |ConsentRequest {
                         capability,
                         subject,
                         ..
                     }| (capability, subject),
                )
                .collect()
        }
    }

    #[test]
    fn every_capability_call_is_denied_without_a_grant() {
        let mut f = fixture(&Capability::ALL, None);
        assert_eq!(f.caps.server_addresses(), Err(CapError::Denied));
        assert!(matches!(f.caps.start_audio(), Err(CapError::Denied)));
        assert!(matches!(f.caps.start_video(), Err(CapError::Denied)));
        assert_eq!(f.counts.opened.load(Ordering::SeqCst), 0);
        assert_eq!(
            f.asked(),
            [
                (Capability::NetworkServer, Some("mc.example.com".to_owned())),
                (Capability::AudioCapture, None),
                (Capability::VideoCapture, None),
            ]
        );
    }

    #[test]
    fn an_undeclared_capability_is_denied_even_when_granted() {
        let mut f = fixture(&[Capability::AudioPlayback], None);
        f.decide(Capability::AudioCapture, GrantState::Granted);
        assert!(matches!(f.caps.start_audio(), Err(CapError::Denied)));
        assert_eq!(f.counts.opened.load(Ordering::SeqCst), 0);
        assert!(f.asked().is_empty());
    }

    #[test]
    fn a_granted_microphone_is_opened_by_the_host_and_closed_on_revoke() {
        let mut f = fixture(&[Capability::AudioCapture], None);
        f.decide(Capability::AudioCapture, GrantState::Granted);
        let format = f.caps.start_audio().unwrap();
        assert_eq!((format.sample_rate, format.channels), (48_000, 1));
        f.caps.start_audio().unwrap();
        assert_eq!(f.counts.opened.load(Ordering::SeqCst), 1);
        assert_eq!(f.caps.read_audio(100).unwrap(), [7; 4]);

        f.decide(Capability::AudioCapture, GrantState::Denied);
        assert_eq!(f.caps.read_audio(100), Err(CapError::Denied));
        f.caps.release(Capability::AudioCapture);
        assert_eq!(f.counts.closed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn reading_before_starting_is_invalid_and_stopping_closes_the_device() {
        let mut f = fixture(&[Capability::AudioCapture], None);
        f.decide(Capability::AudioCapture, GrantState::Granted);
        assert_eq!(f.caps.read_audio(1), Err(CapError::Invalid));
        f.caps.start_audio().unwrap();
        f.caps.release(Capability::AudioCapture);
        assert_eq!(f.counts.closed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn without_a_device_a_granted_capture_is_unavailable() {
        let mut f = fixture(&[Capability::VideoCapture, Capability::AudioCapture], None);
        f.caps.devices.set(Devices::default());
        f.decide(Capability::AudioCapture, GrantState::Granted);
        f.decide(Capability::VideoCapture, GrantState::Granted);
        assert!(matches!(f.caps.start_audio(), Err(CapError::Unavailable)));
        assert!(matches!(f.caps.start_video(), Err(CapError::Unavailable)));
    }

    #[test]
    fn a_granted_camera_delivers_frames() {
        let mut f = fixture(&[Capability::VideoCapture], None);
        f.decide(Capability::VideoCapture, GrantState::Granted);
        let format = f.caps.start_video().unwrap();
        assert_eq!((format.width, format.height, format.fps), (2, 1, 30));
        let frame = f.caps.read_video().unwrap().unwrap();
        assert_eq!((frame.width, frame.rgba.len()), (2, 8));
    }

    #[test]
    fn sound_sources_play_without_a_prompt_and_stop_when_revoked() {
        let mut f = fixture(&[Capability::AudioPlayback], None);
        let first = f.caps.open_source(48_000).unwrap();
        let second = f.caps.open_source(24_000).unwrap();
        f.caps.move_source(first, [1.0, 2.0, 3.0]).unwrap();
        f.caps.push_samples(first, vec![1, 2, 3]).unwrap();
        f.caps.close_source(second);
        f.caps.release(Capability::AudioPlayback);
        let events = f.playback.take();
        let kinds: Vec<_> = events
            .iter()
            .map(|event| match event {
                PlaybackEvent::Open { sample_rate, .. } => format!("open {sample_rate}"),
                PlaybackEvent::Move { position, .. } => format!("move {position:?}"),
                PlaybackEvent::Push { samples, .. } => format!("push {}", samples.len()),
                PlaybackEvent::Close { .. } => "close".to_owned(),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "open 48000",
                "open 24000",
                "move [1.0, 2.0, 3.0]",
                "push 3",
                "close",
                "close"
            ]
        );
        assert!(f.asked().is_empty());
        assert_eq!(f.caps.push_samples(first, vec![0]), Err(CapError::Invalid));
    }

    #[test]
    fn playback_checks_its_arguments_and_limits() {
        let mut f = fixture(&[Capability::AudioPlayback], None);
        assert_eq!(f.caps.open_source(100), Err(CapError::Invalid));
        assert_eq!(f.caps.open_source(96_000), Err(CapError::Invalid));
        let source = f.caps.open_source(48_000).unwrap();
        assert_eq!(
            f.caps.move_source(source, [f64::NAN, 0.0, 0.0]),
            Err(CapError::Invalid)
        );
        assert_eq!(f.caps.move_source(99, [0.0; 3]), Err(CapError::Invalid));
        assert_eq!(
            f.caps.push_samples(source, vec![0; MAX_PUSH_SAMPLES + 1]),
            Err(CapError::Limit)
        );
        for _ in 1..MAX_SOURCES {
            f.caps.open_source(48_000).unwrap();
        }
        assert_eq!(f.caps.open_source(48_000), Err(CapError::Limit));
    }

    #[test]
    fn a_revoked_playback_capability_is_denied() {
        let mut f = fixture(&[Capability::AudioPlayback], None);
        f.decide(Capability::AudioPlayback, GrantState::Denied);
        assert_eq!(f.caps.open_source(48_000), Err(CapError::Denied));
    }

    #[test]
    fn dropping_the_mod_closes_its_sources_and_devices() {
        let mut f = fixture(&[Capability::AudioPlayback, Capability::AudioCapture], None);
        f.decide(Capability::AudioCapture, GrantState::Granted);
        f.caps.open_source(48_000).unwrap();
        f.caps.start_audio().unwrap();
        let Fixture {
            caps,
            playback,
            counts,
            ..
        } = f;
        drop(caps);
        assert!(matches!(
            playback.take().last(),
            Some(PlaybackEvent::Close { .. })
        ));
        assert_eq!(counts.closed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_server_addresses_need_a_joined_server_and_its_grant() {
        let f = fixture(&[Capability::NetworkServer], None);
        f.grants.set_server(None);
        assert_eq!(f.caps.server_addresses(), Err(CapError::Unavailable));
        f.grants.set_server(Some(ServerEndpoint {
            name: "mc.example.com".to_owned(),
            addresses: vec![Ipv4Addr::new(203, 0, 113, 5).into()],
        }));
        assert_eq!(f.caps.server_addresses(), Err(CapError::Denied));
        f.decide(Capability::NetworkServer, GrantState::Granted);
        assert_eq!(
            f.caps.server_addresses(),
            Ok(vec!["203.0.113.5".to_owned()])
        );
        let other = fixture(&[Capability::NetworkHost], None);
        assert_eq!(other.caps.server_addresses(), Err(CapError::Denied));
    }

    fn wait_for_pick(caps: &mut ModCaps) -> PickPoll {
        let started = Instant::now();
        loop {
            match caps.poll_pick() {
                PickPoll::Waiting if started.elapsed() < Duration::from_secs(5) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                other => return other,
            }
        }
    }

    #[test]
    fn a_pick_runs_off_the_calling_thread_and_answers_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = fixture(&[Capability::FilesPick], Some(dir.path().to_owned()));
        assert!(matches!(f.caps.poll_pick(), PickPoll::Idle));
        f.caps.request_pick(PickKind::Folder).unwrap();
        assert!(matches!(wait_for_pick(&mut f.caps), PickPoll::Picked(path) if path == dir.path()));
        assert!(matches!(f.caps.poll_pick(), PickPoll::Idle));
    }

    #[test]
    fn a_closed_dialog_is_a_cancelled_pick() {
        let mut f = fixture(&[Capability::FilesPick], None);
        f.caps.request_pick(PickKind::File).unwrap();
        assert!(matches!(wait_for_pick(&mut f.caps), PickPoll::Cancelled));
    }

    #[test]
    fn a_machine_without_a_dialog_answers_unavailable_not_cancelled() {
        let mut f = fixture(&[Capability::FilesPick], None);
        f.caps.devices.set(Devices::default());
        assert_eq!(
            f.caps.request_pick(PickKind::File),
            Err(CapError::Unavailable)
        );
        assert!(matches!(f.caps.poll_pick(), PickPoll::Idle));
    }

    #[test]
    fn a_second_request_waits_for_the_first_and_a_revoke_drops_it() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        let mut f = fixture(&[Capability::FilesPick], Some(dir.path().to_owned()));
        f.caps.request_pick(PickKind::File).unwrap();
        assert_eq!(f.caps.request_pick(PickKind::File), Err(CapError::Limit));
        f.caps.release(Capability::FilesPick);
        assert!(matches!(f.caps.poll_pick(), PickPoll::Idle));
        f.decide(Capability::FilesPick, GrantState::Denied);
        assert_eq!(f.caps.request_pick(PickKind::File), Err(CapError::Denied));
    }
}
