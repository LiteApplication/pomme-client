use std::fs;
use std::net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use pomme_mods::{
    AudioFormat, AudioInput, Capability, CaptureBackend, ConsentRequest, Devices, FilePicker,
    GrantState, Lifecycle, ModHost, NoCapture, PickKind, ServerEndpoint, Severity, Unavailable,
    VideoInput,
};

mod common;

use common::{Installed, build, install, load};

const EXAMPLE: &str = "capabilities";
const MOD: &str = "capabilities";
const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const OTHER: &str = "127.0.0.2";

fn built_wasm() -> &'static Path {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| build(EXAMPLE, ""))
}

fn installed() -> Installed {
    let installed = install(EXAMPLE, built_wasm());
    for entry in installed.host.entries() {
        assert_eq!(entry.disabled, None);
    }
    assert_eq!(
        installed.host.entries().count(),
        1,
        "{:?}",
        installed.host.load_failures()
    );
    installed
}

fn tick(installed: &mut Installed) -> Vec<String> {
    installed.host.notify(Lifecycle::TickEnd);
    results(installed)
}

fn results(installed: &Installed) -> Vec<String> {
    fs::read_to_string(
        installed
            .dir
            .path()
            .join("mod-data/capabilities/result.txt"),
    )
    .map(|text| text.lines().map(str::to_owned).collect())
    .unwrap_or_default()
}

fn line(lines: &[String], name: &str) -> String {
    lines
        .iter()
        .find_map(|line| line.strip_prefix(name).map(|rest| rest.trim().to_owned()))
        .unwrap_or_else(|| panic!("no {name} line in {lines:?}"))
}

fn aim(installed: &Installed, targets: &[String]) {
    let dir = installed.dir.path().join("mod-data/capabilities");
    fs::create_dir_all(&dir).expect("data dir");
    fs::write(dir.join("targets.txt"), targets.join("\n")).expect("targets");
}

fn asked(host: &ModHost) -> Vec<(Capability, Option<String>)> {
    host.consent_prompts()
        .into_iter()
        .map(|prompt| (prompt.request.capability, prompt.request.subject))
        .collect()
}

fn asked_hosts(host: &ModHost) -> Vec<String> {
    asked(host)
        .into_iter()
        .filter(|(capability, _)| *capability == Capability::NetworkHost)
        .filter_map(|(_, host)| host)
        .collect()
}

fn answer(host: &mut ModHost, capability: Capability, subject: Option<&str>, allow: bool) {
    let request = ConsentRequest {
        mod_id: MOD.to_owned(),
        capability,
        subject: subject.map(str::to_owned),
    };
    host.answer_consent(&request, allow)
        .expect("answer is saved");
}

fn restart(installed: &mut Installed) {
    installed.host.unload(MOD);
    installed.host.load_enabled();
}

fn join(host: &mut ModHost) {
    host.set_server(Some(ServerEndpoint {
        name: "play.example.com".to_owned(),
        addresses: vec![LOOPBACK],
    }));
}

struct Mic;

impl AudioInput for Mic {
    fn format(&self) -> AudioFormat {
        AudioFormat {
            sample_rate: 16_000,
            channels: 1,
        }
    }

    fn read(&mut self, max_samples: usize) -> Vec<i16> {
        vec![1; max_samples.min(8)]
    }
}

struct Microphone;

impl CaptureBackend for Microphone {
    fn open_audio(&self) -> Result<Box<dyn AudioInput>, Unavailable> {
        Ok(Box::new(Mic))
    }

    fn open_video(&self) -> Result<Box<dyn VideoInput>, Unavailable> {
        NoCapture.open_video()
    }
}

fn with_microphone(host: &mut ModHost) {
    host.set_devices(Devices {
        capture: Arc::new(Microphone),
        ..Devices::default()
    });
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn every_capability_is_denied_until_granted_and_the_player_is_asked() {
    let mut installed = installed();
    with_microphone(&mut installed.host);
    let lines = tick(&mut installed);
    assert_eq!(line(&lines, "microphone"), "denied");
    assert_eq!(line(&lines, "camera"), "denied");
    assert_eq!(line(&lines, "server"), "unavailable");
    assert_eq!(line(&lines, "playback"), "ok");
    assert_eq!(line(&lines, "pick"), "unavailable");
    assert_eq!(
        asked(&installed.host),
        [
            (Capability::AudioCapture, None),
            (Capability::VideoCapture, None)
        ]
    );

    answer(&mut installed.host, Capability::AudioCapture, None, true);
    let lines = tick(&mut installed);
    assert_eq!(line(&lines, "microphone"), "ok");
    assert_eq!(line(&lines, "camera"), "denied");
}

struct Dialog(PathBuf);

impl FilePicker for Dialog {
    fn pick(&self, _title: &str, _kind: PickKind) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_picked_folder_is_readable_through_std_fs_after_the_mod_already_used_it() {
    let mut installed = installed();
    let folder = tempfile::tempdir().expect("folder");
    fs::write(folder.path().join("hello.txt"), "from the player").expect("file");
    installed.host.set_devices(Devices {
        picker: Arc::new(Dialog(folder.path().to_owned())),
        ..Devices::default()
    });
    tick(&mut installed);
    let mut lines = Vec::new();
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(10));
        lines = tick(&mut installed);
        if lines.iter().any(|line| line.starts_with("read ")) {
            break;
        }
    }
    assert_eq!(line(&lines, "picked"), "/picked/1");
    assert_eq!(line(&lines, "read"), "from the player");
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_granted_capability_without_a_device_is_unavailable_not_denied() {
    let mut installed = installed();
    answer(&mut installed.host, Capability::VideoCapture, None, true);
    let lines = tick(&mut installed);
    assert_eq!(line(&lines, "camera"), "unavailable");
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn revoking_takes_effect_at_once_and_decisions_survive_a_restart() {
    let mut installed = installed();
    with_microphone(&mut installed.host);
    tick(&mut installed);
    answer(&mut installed.host, Capability::AudioCapture, None, true);
    assert_eq!(line(&tick(&mut installed), "microphone"), "ok");

    installed
        .host
        .set_capability(MOD, Capability::AudioCapture, Some(GrantState::Denied))
        .expect("saved");
    restart(&mut installed);
    with_microphone(&mut installed.host);
    assert_eq!(line(&tick(&mut installed), "microphone"), "denied");

    let file = installed.dir.path().join("config/mod-grants.json");
    assert!(
        fs::read_to_string(file)
            .expect("grants file")
            .contains("audio.capture")
    );
    let mut reloaded = load(&installed.dir);
    with_microphone(&mut reloaded);
    assert_eq!(
        reloaded
            .capabilities(MOD)
            .into_iter()
            .find(|status| status.capability == Capability::AudioCapture)
            .map(|status| status.access),
        Some(pomme_mods::Access::Denied)
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_joined_server_is_reachable_on_any_port_after_one_consent() {
    let mut installed = installed();
    join(&mut installed.host);
    let tcp = TcpListener::bind((LOOPBACK, 0)).expect("tcp");
    let udp = UdpSocket::bind((LOOPBACK, 0)).expect("udp");
    udp.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let tcp_target = format!("{LOOPBACK}:{}", tcp.local_addr().expect("addr").port());
    let udp_target = format!("{LOOPBACK}:{}", udp.local_addr().expect("addr").port());
    aim(
        &installed,
        &[format!("tcp {tcp_target}"), format!("udp {udp_target}")],
    );

    let lines = tick(&mut installed);
    assert_eq!(line(&lines, &format!("tcp {tcp_target}")), "denied");
    assert_eq!(line(&lines, &format!("udp {udp_target}")), "denied");
    assert_eq!(line(&lines, "server"), "denied");
    assert_eq!(
        asked(&installed.host)
            .into_iter()
            .filter(|(capability, _)| *capability == Capability::NetworkServer)
            .count(),
        1
    );

    answer(
        &mut installed.host,
        Capability::NetworkServer,
        Some("play.example.com"),
        true,
    );
    let lines = tick(&mut installed);
    assert_eq!(line(&lines, &format!("tcp {tcp_target}")), "ok");
    assert_eq!(line(&lines, &format!("udp {udp_target}")), "ok");
    assert_eq!(line(&lines, "server"), "ok");
    tcp.accept().expect("the mod connected");
    let mut buffer = [0; 8];
    let (read, _) = udp.recv_from(&mut buffer).expect("the mod sent");
    assert_eq!(&buffer[..read], b"ping");
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn revoking_the_server_closes_a_held_connection_without_a_restart() {
    let mut installed = installed();
    join(&mut installed.host);
    let tcp = TcpListener::bind((LOOPBACK, 0)).expect("tcp");
    let target = format!("{LOOPBACK}:{}", tcp.local_addr().expect("addr").port());
    aim(&installed, &[format!("hold {target}")]);
    tick(&mut installed);
    answer(
        &mut installed.host,
        Capability::NetworkServer,
        Some("play.example.com"),
        true,
    );
    assert_eq!(line(&tick(&mut installed), &format!("hold {target}")), "ok");
    assert_eq!(line(&tick(&mut installed), &format!("hold {target}")), "ok");

    installed
        .host
        .set_capability(MOD, Capability::NetworkServer, Some(GrantState::Denied))
        .expect("saved");
    let after = line(&tick(&mut installed), &format!("hold {target}"));
    assert_ne!(after, "ok", "the revoked connection must not carry data");
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_host_is_asked_by_name_and_its_grant_covers_the_addresses_it_resolves_to() {
    let mut installed = installed();
    let tcp = TcpListener::bind((LOOPBACK, 0)).expect("tcp");
    let target = format!("localhost:{}", tcp.local_addr().expect("addr").port());
    aim(&installed, &[format!("tcp {target}")]);

    let lines = tick(&mut installed);
    assert_eq!(line(&lines, &format!("tcp {target}")), "denied");
    assert_eq!(asked_hosts(&installed.host), ["localhost"]);

    answer(
        &mut installed.host,
        Capability::NetworkHost,
        Some("localhost"),
        true,
    );
    assert_eq!(line(&tick(&mut installed), &format!("tcp {target}")), "ok");
    assert!(asked_hosts(&installed.host).is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn other_hosts_are_asked_one_by_one_and_remembered() {
    let mut installed = installed();
    let first = TcpListener::bind((LOOPBACK, 0)).expect("first");
    let second = TcpListener::bind((OTHER, 0)).expect("second");
    let first_target = format!("{LOOPBACK}:{}", first.local_addr().expect("addr").port());
    let second_target = format!("{OTHER}:{}", second.local_addr().expect("addr").port());
    aim(
        &installed,
        &[
            format!("tcp {first_target}"),
            format!("tcp {second_target}"),
        ],
    );

    tick(&mut installed);
    assert_eq!(
        asked_hosts(&installed.host),
        [LOOPBACK.to_string(), OTHER.to_owned()]
    );

    answer(
        &mut installed.host,
        Capability::NetworkHost,
        Some(&LOOPBACK.to_string()),
        true,
    );
    answer(
        &mut installed.host,
        Capability::NetworkHost,
        Some(OTHER),
        false,
    );
    let lines = tick(&mut installed);
    assert_eq!(line(&lines, &format!("tcp {first_target}")), "ok");
    assert_eq!(line(&lines, &format!("tcp {second_target}")), "denied");
    assert!(
        asked_hosts(&installed.host).is_empty(),
        "a refusal is remembered too"
    );
    first.accept().expect("the mod connected");

    let mut again = Installed {
        host: load(&installed.dir),
        dir: installed.dir,
    };
    let lines = tick(&mut again);
    assert_eq!(line(&lines, &format!("tcp {first_target}")), "ok");
    assert_eq!(line(&lines, &format!("tcp {second_target}")), "denied");
    assert!(asked_hosts(&again.host).is_empty());
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn the_prompt_names_the_mod_and_the_thing_and_grants_nothing() {
    let mut installed = installed();
    tick(&mut installed);
    let prompts = installed.host.consent_prompts();
    assert_eq!(prompts.len(), 2);
    let microphone = &prompts[0];
    assert!(microphone.title.contains("Capabilities"));
    assert!(microphone.title.contains("microphone"));
    assert_eq!(microphone.severity, Severity::Warning);
    assert!(
        tick(&mut installed)
            .iter()
            .any(|line| line == "microphone denied")
    );
}

#[test]
#[ignore = "builds the example for wasm32-wasip2"]
fn a_mod_using_an_interface_it_did_not_declare_fails_to_load() {
    let installed = installed();
    let manifest = installed
        .dir
        .path()
        .join("mods/capabilities/pomme.mod.json");
    let text = fs::read_to_string(&manifest).expect("manifest");
    fs::write(&manifest, text.replace("\"audio.capture\",", "")).expect("manifest");
    let host = load(&installed.dir);
    assert_eq!(host.entries().count(), 0);
    let reason = format!("{:?}", host.load_failures());
    assert!(reason.contains("audio-capture"), "{reason}");
}
