use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::net::{TcpStream, UdpSocket};

use pomme_sdk::capabilities::{
    self, Camera, Error, Microphone, PickKind, PickStatus, SoundSource, is_denied,
};
use pomme_sdk::events::ClientTickEvents;
use pomme_sdk::{lifecycle, mod_main, paths};

mod_main!("pomme.mod.json");

const RESULT: &str = "result.txt";
const TARGETS: &str = "targets.txt";

thread_local! {
    static HELD: RefCell<Held> = RefCell::new(Held::default());
}

#[derive(Default)]
struct Held {
    microphone: Option<Microphone>,
    camera: Option<Camera>,
    source: Option<SoundSource>,
    pick: Option<String>,
    streams: HashMap<String, TcpStream>,
}

fn outcome<T>(result: &Result<T, Error>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.name().to_owned(),
    }
}

fn io_outcome<T>(result: &std::io::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) if is_denied(error) => "denied".to_owned(),
        Err(error) => format!("{:?}", error.kind()).to_lowercase(),
    }
}

fn keep<T>(held: &mut Option<T>, open: impl FnOnce() -> Result<T, Error>) -> String {
    if held.is_some() {
        return "ok".to_owned();
    }
    let result = open();
    let text = outcome(&result);
    *held = result.ok();
    text
}

fn open_source() -> Result<SoundSource, Error> {
    let source = SoundSource::open(48_000)?;
    source.push(&[0; 480])?;
    Ok(source)
}

fn probe() -> Vec<String> {
    let mut lines = Vec::new();
    HELD.with_borrow_mut(|held| {
        lines.push(format!(
            "microphone {}",
            keep(&mut held.microphone, Microphone::start)
        ));
        lines.push(format!("camera {}", keep(&mut held.camera, Camera::start)));
        lines.push(format!("playback {}", keep(&mut held.source, open_source)));
    });
    lines.push(format!(
        "server {}",
        outcome(&capabilities::server_addresses())
    ));
    HELD.with_borrow_mut(|held| {
        if held.pick.as_deref().is_none_or(|state| state == "denied") {
            let requested = outcome(&capabilities::request_pick(PickKind::Folder));
            held.pick = Some(requested);
        }
        lines.push(format!("pick {}", held.pick.as_deref().unwrap_or("none")));
        if let PickStatus::Picked(path) = capabilities::poll_pick() {
            lines.push(format!("picked {path}"));
            let read = fs::read_to_string(format!("{path}/hello.txt"));
            lines.push(format!("read {}", read.unwrap_or_else(|error| error.to_string())));
        }
    });
    if let Ok(targets) = fs::read_to_string(format!("{}/{TARGETS}", paths::DATA)) {
        for line in targets.lines() {
            match line.split_once(' ') {
                Some(("tcp", address)) => lines.push(format!(
                    "tcp {address} {}",
                    io_outcome(&TcpStream::connect(address))
                )),
                Some(("hold", address)) => lines.push(format!(
                    "hold {address} {}",
                    HELD.with_borrow_mut(|held| hold(&mut held.streams, address))
                )),
                Some(("udp", address)) => {
                    lines.push(format!("udp {address} {}", io_outcome(&udp_send(address))))
                }
                _ => {}
            }
        }
    }
    lines
}

fn hold(streams: &mut HashMap<String, TcpStream>, address: &str) -> String {
    if !streams.contains_key(address) {
        match TcpStream::connect(address) {
            Ok(stream) => {
                streams.insert(address.to_owned(), stream);
            }
            Err(error) => return io_outcome::<()>(&Err(error)),
        }
    }
    let written = streams
        .get_mut(address)
        .map(|stream| stream.write_all(b"x").and_then(|()| stream.flush()));
    match written {
        Some(Ok(())) => "ok".to_owned(),
        Some(Err(error)) => format!("{:?}", error.kind()).to_lowercase(),
        None => "gone".to_owned(),
    }
}

fn udp_send(address: &str) -> std::io::Result<usize> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.connect(address)?;
    socket.send(b"ping")
}

#[lifecycle(register)]
fn register() {
    ClientTickEvents::end_client_tick().register(|| {
        let lines = probe();
        let written = fs::File::create(format!("{}/{RESULT}", paths::DATA))
            .and_then(|mut file| file.write_all(lines.join("\n").as_bytes()));
        if let Err(error) = written {
            pomme_sdk::error(&format!("cannot write {RESULT}: {error}"));
        }
    });
}
