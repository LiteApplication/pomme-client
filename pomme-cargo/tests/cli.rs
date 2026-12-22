use std::fs;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use pomme_mods::{Hook, ModHost, ModStorage, TRUSTED_KEYS_FILE, Verification, discover};
use tempfile::TempDir;

const MOD_TARGET: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/mod-examples/cargo-pomme"
);

fn cargo_pomme() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-pomme"));
    command.arg("pomme");
    command
}

fn succeeds(command: &mut Command) -> String {
    let output = command.output().expect("cargo-pomme runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "builds a mod for wasm32-wasip2"]
fn a_new_mod_packs_signs_and_loads() {
    let dir = TempDir::new().expect("temp dir");
    succeeds(
        cargo_pomme()
            .args(["new", "demo_mod", "--path"])
            .arg(dir.path()),
    );
    let project = dir.path().join("demo_mod");
    let key = dir.path().join("author.key");
    let keygen = succeeds(cargo_pomme().arg("keygen").arg("--out").arg(&key));
    let key_id = keygen
        .lines()
        .find_map(|line| line.strip_prefix("Key id: "))
        .expect("keygen prints the key id")
        .to_owned();
    let public = fs::read_to_string(dir.path().join("author.key.pub")).expect("public key");

    let zip = dir.path().join("demo_mod.zip");
    succeeds(
        cargo_pomme()
            .env("CARGO_TARGET_DIR", MOD_TARGET)
            .args(["pack", "--dir"])
            .arg(&project)
            .arg("--key")
            .arg(&key)
            .arg("--out")
            .arg(&zip),
    );

    let profile = dir.path().join("profile");
    fs::create_dir_all(profile.join("mods")).expect("mods dir");
    fs::create_dir_all(profile.join("config")).expect("config dir");
    fs::copy(&zip, profile.join("mods/demo_mod.zip")).expect("install");
    fs::write(
        profile.join("config").join(TRUSTED_KEYS_FILE),
        format!(
            r#"{{"keys":{{"{key_id}":{{"publicKey":"{}","label":"Author"}}}}}}"#,
            public.trim()
        ),
    )
    .expect("trusted keys");

    let discovery = discover(&profile.join("mods"));
    assert!(discovery.failures.is_empty(), "{:?}", discovery.failures);
    let host = ModHost::new(
        discovery.mods,
        &ModStorage::new(profile.join("mod-data"), profile.join("config")),
    );
    let entry = host.entries().next().expect("the mod loads");
    assert_eq!(entry.disabled, None);
    assert_eq!(
        *entry.verification,
        Verification::Trusted {
            key_id,
            label: Some("Author".to_owned())
        }
    );
    assert!(host.wants(Hook::BuildView));
}

#[cfg(unix)]
#[test]
fn run_installs_the_mod_and_leaves_the_client_running_on_save() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().expect("temp dir");
    let project = dir.path().join("demo");
    fs::create_dir_all(project.join("assets/demo")).expect("assets");
    fs::write(
        project.join("pomme.mod.json"),
        r#"{"schemaVersion":1,"id":"demo","version":"1.0.0"}"#,
    )
    .expect("manifest");
    let asset = project.join("assets/demo/a.txt");
    fs::write(&asset, "one").expect("asset");

    let log = dir.path().join("launches");
    let stop = dir.path().join("stop");
    let client = dir.path().join("client.sh");
    fs::write(
        &client,
        format!(
            "#!/bin/sh\necho \"$@\" >> {}\nwhile [ ! -e {} ]; do sleep 0.05; done\n",
            log.display(),
            stop.display()
        ),
    )
    .expect("fake client");
    fs::set_permissions(&client, fs::Permissions::from_mode(0o755)).expect("chmod");

    let mut run = cargo_pomme()
        .args(["run", "--dir"])
        .arg(&project)
        .arg("--client")
        .arg(&client)
        .args(["--", "--no-update"])
        .spawn()
        .expect("run starts");
    let launches = || fs::read_to_string(&log).map_or(0, |text| text.lines().count());
    wait_for("the first launch", || launches() == 1);

    let profile = project.join("target/pomme/dev-profile");
    let installed = profile.join("mods/demo/assets/demo/a.txt");
    assert_eq!(fs::read_to_string(&installed).expect("installed"), "one");
    let first = fs::read_to_string(&log).expect("log");
    assert_eq!(
        first.trim(),
        format!("--game-dir {} --watch-mods --no-update", profile.display())
    );

    fs::write(&asset, "two").expect("save");
    wait_for("the new package", || {
        fs::read_to_string(&installed).is_ok_and(|text| text == "two")
    });
    assert_eq!(launches(), 1);

    fs::write(&stop, "").expect("stop");
    wait_for("the run to end", || run.try_wait().expect("wait").is_some());
    assert!(run.wait().expect("status").success());
}
