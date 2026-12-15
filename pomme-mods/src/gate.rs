use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wasmtime_wasi::sockets::SocketAddrUse;

use crate::consent::ConsentRequest;
use crate::grants::{GrantState, GrantStore};
use crate::manifest::Capability;

const MAX_PENDING: usize = 32;

/// The server the player joined, which `network.server` reaches: its name for
/// the prompt and the addresses its name resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEndpoint {
    pub name: String,
    pub addresses: Vec<IpAddr>,
}

struct Shared {
    store: GrantStore,
    config_dir: Option<PathBuf>,
    pending: Vec<ConsentRequest>,
    server: Option<ServerEndpoint>,
}

impl Shared {
    fn ask(&mut self, request: ConsentRequest) {
        if self.pending.len() < MAX_PENDING && !self.pending.contains(&request) {
            self.pending.push(request);
        }
    }

    fn save(&self) -> io::Result<()> {
        self.config_dir
            .as_deref()
            .map_or(Ok(()), |dir| self.store.save(dir))
    }
}

/// The grant store and the requests waiting for the player, shared by every
/// mod's gate. A gate never waits for the player: a call that needs a decision
/// is refused, the request is queued here, and the mod asks again later.
#[derive(Clone)]
pub(crate) struct Grants(Arc<Mutex<Shared>>);

impl Default for Grants {
    fn default() -> Self {
        Self::new(GrantStore::default(), None)
    }
}

impl Grants {
    pub(crate) fn new(store: GrantStore, config_dir: Option<PathBuf>) -> Self {
        Self(Arc::new(Mutex::new(Shared {
            store,
            config_dir,
            pending: Vec::new(),
            server: None,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn read<R>(&self, read: impl FnOnce(&GrantStore) -> R) -> R {
        read(&self.lock().store)
    }

    /// Applies `change` to the store and saves it; the store is put back when
    /// saving fails.
    pub(crate) fn update(&self, change: impl FnOnce(&mut GrantStore)) -> io::Result<()> {
        let mut shared = self.lock();
        let previous = shared.store.clone();
        change(&mut shared.store);
        shared.save().inspect_err(|_| shared.store = previous)
    }

    /// Forgets what the player decided about capabilities the mod no longer
    /// declares, saving only when something went.
    pub(crate) fn retain_declared(&self, mod_id: &str, declared: &[Capability]) -> io::Result<()> {
        let mut shared = self.lock();
        let previous = shared.store.clone();
        if shared.store.retain_declared(mod_id, declared) {
            shared.save().inspect_err(|_| shared.store = previous)?;
        }
        Ok(())
    }

    pub(crate) fn pending(&self) -> Vec<ConsentRequest> {
        self.lock().pending.clone()
    }

    pub(crate) fn forget_pending(&self, matches: impl Fn(&ConsentRequest) -> bool) {
        self.lock().pending.retain(|request| !matches(request));
    }

    pub(crate) fn set_server(&self, server: Option<ServerEndpoint>) {
        self.lock().server = server;
    }

    pub(crate) fn gate(
        &self,
        mod_id: &str,
        signer: Option<&str>,
        declared: &[Capability],
        refused: bool,
    ) -> ModGate {
        ModGate {
            grants: self.clone(),
            mod_id: mod_id.into(),
            signer: signer.map(Arc::from),
            declared: declared.into(),
            refused,
            resolved: Arc::default(),
            resolver: system_resolver,
        }
    }
}

/// What one mod may use right now. It reads the live grants on every call, so
/// a grant or a revoke applies at once.
#[derive(Clone)]
pub(crate) struct ModGate {
    grants: Grants,
    mod_id: Arc<str>,
    signer: Option<Arc<str>>,
    declared: Arc<[Capability]>,
    refused: bool,
    /// The addresses a name the player allowed resolved to, so a connection to
    /// one of them counts as a connection to that name.
    resolved: Arc<Mutex<HashMap<IpAddr, HashSet<String>>>>,
    resolver: fn(&str) -> Vec<IpAddr>,
}

fn system_resolver(name: &str) -> Vec<IpAddr> {
    (name, 0)
        .to_socket_addrs()
        .map(|addresses| {
            addresses
                .map(|address| address.ip().to_canonical())
                .collect()
        })
        .unwrap_or_default()
}

/// How a host is keyed in the grants: lowercase, without a trailing dot.
fn host_key(name: &str) -> String {
    name.trim().trim_end_matches('.').to_ascii_lowercase()
}

impl ModGate {
    pub(crate) fn declares(&self, capability: Capability) -> bool {
        self.declared.contains(&capability)
    }

    pub(crate) fn declares_network(&self) -> bool {
        self.declares(Capability::NetworkServer) || self.declares(Capability::NetworkHost)
    }

    fn signer(&self) -> Option<&str> {
        self.signer.as_deref()
    }

    fn request(&self, capability: Capability, subject: Option<String>) -> ConsentRequest {
        ConsentRequest {
            mod_id: self.mod_id.to_string(),
            capability,
            subject,
        }
    }

    /// Whether the mod may use a capability that is not tied to an address.
    /// One that needs the player's consent and has none queues the request.
    pub(crate) fn allows(&self, capability: Capability) -> bool {
        if self.refused || !self.declares(capability) {
            return false;
        }
        let mut shared = self.grants.lock();
        match shared
            .store
            .capability(&self.mod_id, self.signer(), capability)
        {
            Some(state) => state == GrantState::Granted,
            None if !capability.asks_consent() => true,
            None if capability == Capability::NetworkServer => {
                let Some(name) = shared.server.as_ref().map(|server| server.name.clone()) else {
                    return false;
                };
                shared.ask(self.request(capability, Some(name)));
                false
            }
            None => {
                shared.ask(self.request(capability, None));
                false
            }
        }
    }

    /// The addresses of the joined server, whether or not the mod may use them.
    pub(crate) fn server_addresses(&self) -> Option<Vec<IpAddr>> {
        self.grants
            .lock()
            .server
            .as_ref()
            .map(|server| server.addresses.clone())
    }

    /// Whether the mod may use an address: the joined server's with
    /// `network.server`, any other with `network.host` once the player allowed
    /// that host. An address the player was not asked about is refused and
    /// queued as a request.
    fn remote_allowed(&self, ip: IpAddr) -> bool {
        if self.refused {
            return false;
        }
        let ip = ip.to_canonical();
        let mut shared = self.grants.lock();
        let server = shared
            .server
            .as_ref()
            .filter(|server| {
                self.declares(Capability::NetworkServer) && server.addresses.contains(&ip)
            })
            .map(|server| server.name.clone());
        if let Some(name) = server {
            match shared
                .store
                .capability(&self.mod_id, self.signer(), Capability::NetworkServer)
            {
                Some(GrantState::Granted) => return true,
                None => {
                    shared.ask(self.request(Capability::NetworkServer, Some(name)));
                    return false;
                }
                Some(GrantState::Denied) => {}
            }
        }
        if !self.declares(Capability::NetworkHost) {
            return false;
        }
        let names: Vec<String> = self
            .resolved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&ip)
            .map(|names| names.iter().cloned().collect())
            .unwrap_or_default();
        if names.iter().any(|name| {
            shared.store.host(&self.mod_id, self.signer(), name) == Some(GrantState::Granted)
        }) {
            return true;
        }
        let host = ip.to_string();
        match shared.store.host(&self.mod_id, self.signer(), &host) {
            Some(state) => state == GrantState::Granted,
            None => {
                shared.ask(self.request(Capability::NetworkHost, Some(host)));
                false
            }
        }
    }

    /// Whether the mod may look a name up. Grants are per name: an unanswered
    /// name queues the request and nothing is resolved before the player says
    /// yes. The addresses of an allowed name are remembered, so a connection to
    /// one of them is covered by the grant of the name.
    pub(crate) fn lookup_allowed(&self, name: &str) -> bool {
        if self.refused || !self.declares(Capability::NetworkHost) {
            return false;
        }
        let host = host_key(name);
        let state = {
            let mut shared = self.grants.lock();
            let state = shared.store.host(&self.mod_id, self.signer(), &host);
            if state.is_none() {
                shared.ask(self.request(Capability::NetworkHost, Some(host.clone())));
            }
            state
        };
        if state != Some(GrantState::Granted) {
            return false;
        }
        if host.parse::<IpAddr>().is_err() {
            let addresses = (self.resolver)(&host);
            let mut resolved = self.resolved.lock().unwrap_or_else(PoisonError::into_inner);
            for address in addresses {
                resolved.entry(address).or_default().insert(host.clone());
            }
        }
        true
    }

    /// The check `wasmtime-wasi` runs for every address a socket uses. Servers
    /// are never listened on; binds are only to the wildcard address that a
    /// connect or send binds implicitly.
    pub(crate) fn socket_allowed(&self, addr: SocketAddr, usage: SocketAddrUse) -> bool {
        match usage {
            SocketAddrUse::TcpListen | SocketAddrUse::TcpAccept => false,
            SocketAddrUse::TcpBind | SocketAddrUse::UdpBind => {
                !self.refused && self.declares_network() && addr.ip().is_unspecified()
            }
            SocketAddrUse::TcpConnect | SocketAddrUse::UdpSend | SocketAddrUse::UdpReceive => {
                self.remote_allowed(addr.ip())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket};

    use super::*;

    const SERVER: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5));
    const OTHER: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn grants() -> Grants {
        let grants = Grants::new(GrantStore::default(), None);
        grants.set_server(Some(ServerEndpoint {
            name: "mc.example.com".to_owned(),
            addresses: vec![SERVER],
        }));
        grants
    }

    fn gate(grants: &Grants, declared: &[Capability]) -> ModGate {
        grants.gate("voice", Some("key"), declared, false)
    }

    fn connect(gate: &ModGate, ip: IpAddr) -> bool {
        gate.socket_allowed(SocketAddr::new(ip, 24454), SocketAddrUse::TcpConnect)
    }

    fn grant(grants: &Grants, capability: Capability) {
        grants
            .update(|store| {
                store.set_capability("voice", Some("key"), capability, Some(GrantState::Granted));
            })
            .unwrap();
    }

    fn grant_host(grants: &Grants, host: &str, state: Option<GrantState>) {
        grants
            .update(|store| store.set_host("voice", Some("key"), host, state))
            .unwrap();
    }

    #[test]
    fn a_capability_without_a_grant_is_denied_and_asked_once() {
        let grants = grants();
        let gate = gate(&grants, &[Capability::AudioCapture]);
        assert!(!gate.allows(Capability::AudioCapture));
        assert!(!gate.allows(Capability::AudioCapture));
        assert_eq!(
            grants.pending(),
            [ConsentRequest {
                mod_id: "voice".to_owned(),
                capability: Capability::AudioCapture,
                subject: None,
            }]
        );
        grant(&grants, Capability::AudioCapture);
        assert!(gate.allows(Capability::AudioCapture));
    }

    #[test]
    fn an_undeclared_capability_is_denied_even_when_granted() {
        let grants = grants();
        grant(&grants, Capability::VideoCapture);
        let gate = gate(&grants, &[Capability::AudioCapture]);
        assert!(!gate.allows(Capability::VideoCapture));
        assert!(grants.pending().is_empty());
    }

    #[test]
    fn a_refused_mod_gets_nothing_and_is_not_asked_about() {
        let grants = grants();
        grant(&grants, Capability::AudioCapture);
        let gate = grants.gate("voice", Some("key"), &Capability::ALL, true);
        assert!(!gate.allows(Capability::AudioCapture));
        assert!(!connect(&gate, SERVER));
        assert!(grants.pending().is_empty());
    }

    #[test]
    fn playback_needs_no_prompt_until_the_player_revokes_it() {
        let grants = grants();
        let gate = gate(&grants, &[Capability::AudioPlayback]);
        assert!(gate.allows(Capability::AudioPlayback));
        grants
            .update(|store| {
                store.set_capability(
                    "voice",
                    Some("key"),
                    Capability::AudioPlayback,
                    Some(GrantState::Denied),
                );
            })
            .unwrap();
        assert!(!gate.allows(Capability::AudioPlayback));
        assert!(grants.pending().is_empty());
    }

    #[test]
    fn the_server_is_reached_on_any_port_after_one_consent() {
        let grants = grants();
        let gate = gate(&grants, &[Capability::NetworkServer]);
        assert!(!connect(&gate, SERVER));
        assert_eq!(
            grants.pending()[0].subject.as_deref(),
            Some("mc.example.com")
        );
        grant(&grants, Capability::NetworkServer);
        for port in [25565, 24454, 1] {
            let addr = SocketAddr::new(SERVER, port);
            assert!(gate.socket_allowed(addr, SocketAddrUse::TcpConnect));
            assert!(gate.socket_allowed(addr, SocketAddrUse::UdpSend));
            assert!(gate.socket_allowed(addr, SocketAddrUse::UdpReceive));
        }
        assert!(!connect(&gate, OTHER));
        assert!(!connect(&gate, LOOPBACK));
    }

    #[test]
    fn the_server_is_out_of_reach_when_none_is_joined() {
        let grants = grants();
        grants.set_server(None);
        let gate = gate(&grants, &[Capability::NetworkServer]);
        grant(&grants, Capability::NetworkServer);
        assert!(!connect(&gate, SERVER));
    }

    #[test]
    fn the_server_is_not_asked_about_before_one_is_joined() {
        let grants = grants();
        grants.set_server(None);
        let gate = gate(&grants, &[Capability::NetworkServer]);
        assert!(!gate.allows(Capability::NetworkServer));
        assert!(grants.pending().is_empty());
        grants.set_server(Some(ServerEndpoint {
            name: "mc.example.com".to_owned(),
            addresses: vec![SERVER],
        }));
        assert_eq!(gate.server_addresses(), Some(vec![SERVER]));
        assert!(!gate.allows(Capability::NetworkServer));
        assert_eq!(grants.pending().len(), 1);
    }

    #[test]
    fn each_host_is_asked_once_and_remembered() {
        let grants = grants();
        let gate = gate(&grants, &[Capability::NetworkHost]);
        assert!(!connect(&gate, OTHER));
        assert!(!connect(&gate, LOOPBACK));
        let asked: Vec<_> = grants
            .pending()
            .into_iter()
            .map(|request| (request.capability, request.subject))
            .collect();
        assert_eq!(
            asked,
            [
                (Capability::NetworkHost, Some("198.51.100.7".to_owned())),
                (Capability::NetworkHost, Some("127.0.0.1".to_owned())),
            ]
        );
        grant_host(&grants, "198.51.100.7", Some(GrantState::Granted));
        grant_host(&grants, "127.0.0.1", Some(GrantState::Denied));
        assert!(connect(&gate, OTHER));
        assert!(!connect(&gate, LOOPBACK));
        assert!(!connect(&gate, SERVER));
        grant_host(&grants, "198.51.100.7", None);
        assert!(!connect(&gate, OTHER));
    }

    #[test]
    fn a_host_grant_does_not_open_the_server_without_network_server() {
        let grants = grants();
        let gate = gate(&grants, &[Capability::NetworkHost]);
        grant(&grants, Capability::NetworkServer);
        assert!(!connect(&gate, SERVER));
        assert_eq!(
            grants.pending()[0].subject.as_deref(),
            Some("203.0.113.5"),
            "the server is asked about as a host"
        );
    }

    #[test]
    fn the_server_is_asked_about_as_the_server_when_both_are_declared() {
        let grants = grants();
        let gate = gate(
            &grants,
            &[Capability::NetworkServer, Capability::NetworkHost],
        );
        assert!(!connect(&gate, SERVER));
        assert_eq!(grants.pending()[0].capability, Capability::NetworkServer);
    }

    #[test]
    fn an_ipv4_mapped_address_is_the_host_it_maps_to() {
        let grants = grants();
        let gate = gate(&grants, &[Capability::NetworkHost]);
        grant_host(&grants, "198.51.100.7", Some(GrantState::Granted));
        let mapped = IpAddr::V6(Ipv4Addr::new(198, 51, 100, 7).to_ipv6_mapped());
        assert!(connect(&gate, mapped));
    }

    #[test]
    fn listening_is_never_allowed_and_binds_stay_on_the_wildcard() {
        let grants = grants();
        let gate = gate(
            &grants,
            &[Capability::NetworkServer, Capability::NetworkHost],
        );
        grant(&grants, Capability::NetworkServer);
        let any = SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0);
        assert!(gate.socket_allowed(any, SocketAddrUse::TcpBind));
        assert!(gate.socket_allowed(any, SocketAddrUse::UdpBind));
        assert!(!gate.socket_allowed(any, SocketAddrUse::TcpListen));
        assert!(!gate.socket_allowed(any, SocketAddrUse::TcpAccept));
        let local = SocketAddr::new(LOOPBACK, 5000);
        assert!(!gate.socket_allowed(local, SocketAddrUse::TcpBind));
        let silent = self::gate(&grants, &[Capability::AudioPlayback]);
        assert!(!silent.socket_allowed(any, SocketAddrUse::UdpBind));
    }

    #[test]
    fn real_loopback_sockets_open_only_where_the_check_allows() {
        let grants = grants();
        let gate = gate(&grants, &[Capability::NetworkHost]);
        let tcp = TcpListener::bind((LOOPBACK, 0)).unwrap();
        let udp = UdpSocket::bind((LOOPBACK, 0)).unwrap();
        let open = |gate: &ModGate| {
            let tcp_ok = gate.socket_allowed(tcp.local_addr().unwrap(), SocketAddrUse::TcpConnect)
                && TcpStream::connect(tcp.local_addr().unwrap()).is_ok();
            let udp_ok = gate.socket_allowed(udp.local_addr().unwrap(), SocketAddrUse::UdpSend)
                && UdpSocket::bind((LOOPBACK, 0))
                    .and_then(|socket| socket.send_to(b"hi", udp.local_addr().unwrap()))
                    .is_ok();
            (tcp_ok, udp_ok)
        };
        assert_eq!(open(&gate), (false, false));
        grant_host(&grants, "127.0.0.1", Some(GrantState::Granted));
        assert_eq!(open(&gate), (true, true));
        let mut datagram = [0u8; 2];
        assert_eq!(udp.recv_from(&mut datagram).unwrap().0, 2);
        grant_host(&grants, "127.0.0.1", Some(GrantState::Denied));
        assert_eq!(open(&gate), (false, false));
    }

    fn resolving(grants: &Grants) -> ModGate {
        let mut gate = gate(grants, &[Capability::NetworkHost]);
        gate.resolver = |name| {
            if name == "voice.example.com" {
                vec![OTHER]
            } else {
                Vec::new()
            }
        };
        gate
    }

    #[test]
    fn a_name_is_not_resolved_until_the_player_allowed_that_name() {
        let grants = grants();
        let gate = resolving(&grants);
        assert!(!gate.lookup_allowed("Voice.Example.com."));
        assert_eq!(
            grants.pending()[0].subject.as_deref(),
            Some("voice.example.com")
        );
        assert!(!connect(&gate, OTHER));
        grant_host(&grants, "voice.example.com", Some(GrantState::Granted));
        assert!(gate.lookup_allowed("voice.example.com"));
    }

    #[test]
    fn the_grant_of_a_name_covers_its_addresses_and_follows_a_revoke() {
        let grants = grants();
        let gate = resolving(&grants);
        grant_host(&grants, "voice.example.com", Some(GrantState::Granted));
        assert!(gate.lookup_allowed("voice.example.com"));
        assert!(connect(&gate, OTHER));
        assert!(!connect(&gate, LOOPBACK));
        grant_host(&grants, "voice.example.com", Some(GrantState::Denied));
        assert!(!connect(&gate, OTHER));
        assert!(!gate.lookup_allowed("voice.example.com"));
    }

    #[test]
    fn an_address_nobody_resolved_is_asked_about_as_an_address() {
        let grants = grants();
        let gate = resolving(&grants);
        assert!(!connect(&gate, OTHER));
        assert_eq!(grants.pending()[0].subject.as_deref(), Some("198.51.100.7"));
    }

    #[test]
    fn lookups_need_network_host_and_a_trusted_mod() {
        let grants = grants();
        grant_host(&grants, "voice.example.com", Some(GrantState::Granted));
        let server_only = gate(&grants, &[Capability::NetworkServer]);
        assert!(!server_only.lookup_allowed("voice.example.com"));
        let refused = grants.gate("voice", Some("key"), &Capability::ALL, true);
        assert!(!refused.lookup_allowed("voice.example.com"));
    }

    #[test]
    fn a_failed_save_puts_the_store_back() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("config");
        std::fs::write(&blocker, "not a folder").unwrap();
        let grants = Grants::new(GrantStore::default(), Some(blocker));
        let result = grants.update(|store| {
            store.set_capability(
                "voice",
                None,
                Capability::AudioCapture,
                Some(GrantState::Granted),
            );
        });
        assert!(result.is_err());
        assert!(
            grants
                .read(|store| store.capability("voice", None, Capability::AudioCapture))
                .is_none()
        );
    }
}
