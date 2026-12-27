# Pomme SDK

Write a Pomme mod in Rust. A mod is a WebAssembly component built for `wasm32-wasip2`
next to a `pomme.mod.json` manifest. This crate holds the types the host and the mod
share, and its macros wire your functions to the host at compile time.

The interface is the WIT package in `pomme-mods/wit/mod.wit` (`pomme:mods`). The SDK
generates its bindings from that file, so there is one definition. It is unstable until
v1.

## Quick start

Install the target once, next to the pinned toolchain of your project:

```sh
rustup target add wasm32-wasip2
```

`Cargo.toml`:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
pomme-sdk = { path = "../pomme-client/pomme-sdk" }
```

`pomme.mod.json`, next to `Cargo.toml`:

```json
{
  "schemaVersion": 1,
  "id": "freecam",
  "version": "1.0.0",
  "wasm": "mod.wasm",
  "hooks": ["build_view", "filter_input"],
  "keybinds": [{ "id": "toggle", "default": "F6", "category": "freecam" }]
}
```

`src/lib.rs`:

```rust,ignore
use pomme_sdk::{InputFrame, RenderView, hook, lifecycle, mod_main};

mod_main!("pomme.mod.json");

#[hook(build_view)]
fn freecam(view: &mut RenderView) {
    view.y += 10.0;
}

#[hook(filter_input)]
fn hold_player(frame: &mut InputFrame) {
    frame.clear_movement();
    frame.clear_look();
    frame.clear_actions();
    frame.lock_hotbar();
}

#[lifecycle(join)]
fn on_join() {
    println!("joined, toggle key is {}", ids::KEY_TOGGLE);
}
```

Build, then put `pomme.mod.json` and the wasm, renamed to the manifest's `wasm` path,
in a folder (or a zip) under the profile's `mods/` folder:

```sh
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/freecam.wasm mod.wasm
```

A complete mod is in `examples/freecam`. It is its own workspace, so the normal Pomme
build never compiles it.

## Macros

`mod_main!("pomme.mod.json")` goes once at the crate root. The path is relative to
`Cargo.toml`. It reads and validates the manifest while compiling and generates:

- `PommeMod`, the type the exports are attached to;
- `ids::MOD_ID` and one `ids::KEY_<ID>` constant per manifest keybind, each an
  `Identifier` such as `freecam:toggle`. A misspelled id is a build error.

`#[hook(build_view)]` and `#[hook(filter_input)]` mark the handler of a hook. The
manifest's `hooks` list and the handlers must match in both directions: a declared
hook without a handler, a handler for an undeclared hook, a hook name the SDK does not
know and a second handler for the same hook are all build errors. The host only calls
hooks that the manifest declares.

- `build_view`: `fn(&mut RenderView)`, called once per frame before the renderer draws.
  Position, look and fov can be overridden. The player itself does not move.
- `filter_input`: `fn(&mut InputFrame)`, called when look input is applied and once per
  tick with the movement keys. Clear movement or look to keep it from the player.

`#[lifecycle(event)]` marks the handler of a lifecycle event: `register`, `unload`,
`tick_start`, `tick_end`, `join`, `disconnect`, `resources_reloaded` or
`config_changed`. Each takes no arguments, and an event without a handler does nothing.
Lifecycle events are not listed in the manifest.

Only these two hooks exist in the SDK for now. A manifest that lists another hook fails
to build.

## Types

Types that carry data keep the names of Minecraft and the WIT: `RenderView`
(position, yaw, pitch, fov, and `delta_seconds`, the real time since the previous frame, read only)
and `InputFrame` (the movement keys, the look delta, the `attack`, `use_item`, `drop` and
`swap_hands` presses and `lock_hotbar`, with `clear_movement`, `clear_look`, `clear_actions` and
`lock_hotbar`). `filter_input` is the one place a mod consumes input by kind: what it leaves is what
the game reads everywhere that tick (the player's movement, jump, sneak and sprint, the input packet to
the server, attack, use, drop, swap), a cleared kind is never seen by the game, and a mod can read the
same fields for its own use, as Freecam moves its camera with the movement keys. A mod can take a
press away but not add one. `lock_hotbar` keeps the held slot from changing (digits, wheel, bumpers).
Hold the player still by clearing movement and look; add the actions you want taken. Because every
consumer reads the filtered frame, the real player stays put and sends neutral input packets. `Identifier` is Minecraft's namespaced id.

## Files and limits

Use `std::fs` on three mounts, named by `pomme_sdk::paths`:

- `/data`: read and write, kept across restarts, updates and crashes;
- `/world`: read and write, a separate folder per world or server, only available while
  joined;
- `/mod`: read only, the files of your package.

`/data` and `/world` share one quota (256 MiB by default). A write past it fails with
the usual storage-full error and the mod keeps running. There are no environment
variables, arguments, stdin or sockets. `println!` and `eprintln!` go to Pomme's log.

Each call into the mod has a fixed instruction budget and the mod has 64 MiB of memory.
A mod that traps, runs out of budget or returns an invalid view (non-finite numbers, fov
outside 0 to 180) is disabled until the game restarts, and its data stays.

## Tests

```sh
just mod-sdk-test
```

runs the compile-fail tests for the macros and an integration test that builds the
example for `wasm32-wasip2` and loads it into the real mod host.

## Not yet

An event layer in the style of Fabric API, `cargo pomme new/run/pack`, signed packages,
`#[state]` segments, `#[block]`, and host imports for keybinds, logging and blocks.