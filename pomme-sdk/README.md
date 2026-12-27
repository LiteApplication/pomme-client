# Pomme SDK

Write a Pomme mod in Rust. A mod is a WebAssembly component built for `wasm32-wasip2`
next to a `pomme.mod.json` manifest. This crate holds the types the host and the mod
share, and its macros wire your functions to the host at compile time.

The interface is the WIT package in `pomme-mods/wit/mod.wit` (`pomme:mods`). The SDK
generates its bindings from that file, so there is one definition, and keeps them to
itself: a mod only sees Rust standard types and the SDK's own. It is unstable until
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
  "keybinds": [
    { "id": "toggle", "name": "Toggle freecam", "default": "F6", "category": "Freecam" }
  ],
  "settings": [
    { "id": "speed", "type": "float", "label": "Speed", "default": 0.5, "min": 0.05, "max": 10 },
    { "id": "smoothing", "type": "float", "label": "Smoothing (seconds)", "default": 0.15, "min": 0, "max": 1 }
  ]
}
```

`src/lib.rs`:

```rust,ignore
use pomme_sdk::{InputFrame, RenderView, hook, info, keys, lifecycle, mod_main};

mod_main!("pomme.mod.json");

#[hook(build_view)]
fn freecam(view: &mut RenderView) {
    view.y += 10.0;
}

#[hook(filter_input)]
fn hold_player(frame: &mut InputFrame) {
    if keys::take_clicks(ids::KEY_TOGGLE) > 0 {
        frame.clear_movement();
        frame.clear_look();
        frame.clear_actions();
        frame.lock_hotbar();
    }
}

#[lifecycle(register)]
fn register() -> Result<(), String> {
    info(&format!("speed is {}", ids::SETTING_SPEED.get()));
    Ok(())
}
```

Build and pack with `cargo pomme` (below), or by hand: put `pomme.mod.json` and the wasm,
renamed to the manifest's `wasm` path, in a folder (or a zip) under the profile's `mods/`
folder:

```sh
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/freecam.wasm mod.wasm
```

A complete mod is in `examples/freecam`. It is its own workspace, so the normal Pomme
build never compiles it.

## Package format

A mod is a folder in the profile's `mods/` folder, or a zip of one (`cargo pomme pack`):

| File | What it holds |
| --- | --- |
| `pomme.mod.json` | The manifest, the only required file |
| `mod.wasm` | The component, at the path the manifest's `wasm` names |
| `blocks/*.json` | Block definitions: properties, shape, light, hardness, sounds, `sound_events`, `tags`, model, cache |
| `screens/*.json` | Container layouts, keyed by menu name, see Screens |
| `assets/<id>/` | Blockstates, models, textures, sounds and lang files, as in a resource pack |
| `signature.json` | The author's signature over the hash of every other file, see Signing |

The manifest's fields, all but `schemaVersion` and `id` and `version` optional:

- `schemaVersion` (1), `id` (lowercase, the mod's namespace), `version` (semver), `name`.
- `depends` and `suggests`: mod id to a version range, with `pomme-api` the API the mod
  targets, see API version. A missing or out-of-range dependency stops the mod loading.
- `wasm`: the component's path. A manifest with `hooks`, `workers` or `bridge` needs it.
- `hooks`: the hooks the mod implements, each at most once. The host never calls an
  undeclared hook. The names are `frames_in`, `events`, `build_view`, `draw_hud`, `raw_input`,
  `filter_input`, `local_player`, `frames_out`, `block_cache`, `item_tooltip`, `screens`,
  `interaction`, `chat` and `sound`. `mod_main!` checks at compile time that the functions
  marked `#[hook(...)]` match the list.
- `keybinds`, `settings`, `state`, `workers`: see Keybinds, settings and logging, and State and
  workers.
- `priority`: `{ "default": 0, "<hook>": 100 }`, see Several mods on one hook.
- `capabilities`: what the mod asks the player to grant, see Capabilities.
- `server`: `{ "requires": true, "namespace": "...", "channels": [...] }` for a mod with a
  companion server mod, see Custom payloads.
- `bridge`: the mod may bind other mods' blocks to a server's state ids, see Bridges.

## cargo pomme

`pomme-cargo` builds the `cargo-pomme` binary. Install it from a Pomme checkout, which
is also where `new` finds this SDK:

```sh
cargo install --path pomme-cargo
```

- `cargo pomme new <id>` makes `<id>/` with `pomme.mod.json`, a `Cargo.toml` that
  depends on `pomme-sdk`, `src/lib.rs` with `mod_main!`, a keybind and a setting,
  `assets/<id>/` and `blocks/`. `--sdk <path>` points it at another copy of this crate
  and `--path` picks the parent folder.
- `cargo pomme pack [--key <file>] [--out <zip>]` builds for `wasm32-wasip2`, stages the
  manifest, the wasm at the manifest's `wasm` path and the `assets/` and `blocks/`
  folders (`.gitkeep` files are left out), and writes `target/pomme/<id>-<version>.zip`.
  Given a key it also writes `signature.json`, see Signing.
- `cargo pomme keygen [--out <file>]` makes a secret key (readable by you only, never
  overwritten) and `<file>.pub` with the public key, and prints the key id.
- `cargo pomme run [--client <binary>] [--profile <dir>] [-- <client args>]` builds the
  mod into `<profile>/mods/<id>/` (default `target/pomme/dev-profile`) and starts the
  client with `--game-dir` on that profile. The client is `--client`, `$POMME_CLIENT` or
  `pomme-client`. Its output, with the mod's log, is the command's output. When you save
  the manifest, the crate or an asset, it rebuilds and installs the package again, and
  the client (started with `--watch-mods`) **reloads** the mod without restarting, see
  Hot reload. A failed build keeps the running client and prints the error.

## Signing

A package can carry a `signature.json` at its root: the SHA-256 of every other file
(paths relative to the root, with `/`, sorted), the id and public key of an Ed25519 key,
and the signature of that list. It is the same for a folder and a zip of it. A key id is
the first 16 bytes of the SHA-256 of the public key, in hex.

At load Pomme checks it and each mod's `ModEntry::verification` is one of:

- `Trusted`: valid, and the key is in `<profile>/config/trusted-keys.json`;
- `Untrusted`: valid, and the key is not trusted;
- `Unsigned`: no `signature.json` (logged as a warning);
- `Invalid`: a file changed, was added or is missing, or the signature does not match
  (logged as a warning).

```json
{ "keys": { "<key id>": { "publicKey": "<hex>", "label": "Alice" } } }
```

`keygen` prints the line to add. A trusted-keys file that does not parse trusts nothing.
The state only changes what the mod list will show and how a later permission prompt is
worded. It grants nothing and does not stop a mod from loading.

## Macros

`mod_main!("pomme.mod.json")` goes once at the crate root. The path is relative to
`Cargo.toml`. It reads and validates the manifest while compiling and generates:

- `PommeMod`, the type the exports are attached to;
- `ids::MOD_ID`, one `ids::KEY_<ID>` constant per manifest keybind, each an
  `Identifier` such as `freecam:toggle`, and one `ids::SETTING_<ID>` constant per
  manifest setting, each a `Setting<T>`. A misspelled id is a build error.

`#[hook(build_view)]` and `#[hook(filter_input)]` mark the handler of a hook. The
manifest's `hooks` list has to declare the hook: a handler for an undeclared hook, a
hook name the SDK does not know and a second handler for the same hook are build
errors. The host only calls hooks that the manifest declares. A declared hook needs a
handler or a listener (see Events); when it has neither, loading fails, see Registration.

- `build_view`: `fn(&mut RenderView)`, called once per frame before the renderer draws.
  Position, look and fov can be overridden. The player itself does not move.
- `filter_input`: `fn(&mut InputFrame)`, called when look input is applied and once per
  tick with the movement keys. Clear movement or look to keep it from the player.
- `events`: the mod is told of chat, block changes, entity spawns and removals and player
  status, see Events.
- `draw_hud`, `item_tooltip` and `local_player` are used through registries, see HUD,
  tooltips and the player.
- `screens`: the mod adds widgets to screens through `ScreenEvents`, see Screens.
- `raw_input`, `interaction`, `chat` and `sound`: the mod sees, changes and cancels input,
  interactions, chat and sounds, see Input, interaction, chat and sound.

`#[lifecycle(event)]` marks the handler of a lifecycle event: `register`, `unload`,
`tick_start`, `tick_end`, `join`, `disconnect`, `resources_reloaded` or
`config_changed`. Each takes no arguments, and an event without a handler does nothing.
Lifecycle events are not listed in the manifest. `register` may return
`Result<(), E: ToString>`: an `Err` fails the load, and the host disables the mod and
keeps the message.

## Events

`pomme_sdk::events` follows Fabric API: an event is reached through a group
(`ClientTickEvents::end_client_tick()`) and listeners are added from
`#[lifecycle(register)]`.

```rust,ignore
use pomme_sdk::events::{ClientReceiveMessageEvents, ClientTickEvents};

#[lifecycle(register)]
fn register() {
    ClientReceiveMessageEvents::chat().register(|message| {
        pomme_sdk::info(&message.text);
    });
    ClientTickEvents::end_client_tick().register(|| {});
}
```

Listeners run in registration order inside their phase. `register_phase(phase, listener)`
puts one in another phase, and `add_phase_ordering(first, second)` makes the listeners of
`first` run before those of `second` (`DEFAULT_PHASE` is the phase of the others). An
ordering that contradicts an earlier one fails registration. `register` and its variants
return a `ListenerId`, and `unregister(id)` takes the listener out again (also from inside
the event; the listeners of `register_cancelled` have `unregister_cancelled`). Registering
while the event runs still fails.

- Always sent, no hook needed: `ClientTickEvents::{start_client_tick, end_client_tick}`,
  `ClientPlayConnectionEvents::{join, disconnect}`,
  `ClientLifecycleEvents::{client_stopping, resources_reloaded}` and
  `ConfigEvents::changed`. They are the lifecycle events.
- Hook `events`: `ClientReceiveMessageEvents::chat`, `ClientLevelEvents::blocks_changed`,
  `ClientEntityEvents::{entity_load, entities_unload}` and
  `ClientPlayerEvents::{health_changed, experience_changed, game_mode_changed,
  dimension_changed}`. A mod is told before the client applies the event. Block names and
  entity kinds are namespaced ids such as `minecraft:stone`.
- Cancelable, because the client has not applied them and dropping one leaves nothing to
  undo: `ClientLevelEvents::before_blocks_change`, `ClientEntityEvents::before_entity_load`
  and `ClientPlayerEvents::before_experience_change`. A listener answers an
  `ActionResult`; anything but `Pass` stops the chain and the client does not apply the
  event, and `register_cancelled` listeners of the mods after hear who cancelled. The
  observing events above (`blocks_changed` ...) are not sent for a cancelled event.
- Observe-only, on purpose: chat (the `chat` hook already cancels and rewrites it),
  `entities_unload` (cancelling would leave an entity the server removed), `health_changed`
  (it drives the death and respawn flow and the food rules), `game_mode_changed` and
  `dimension_changed` (abilities, physics and the world swap depend on them), and the
  screen events (they report what the player already did; the `screens` hook controls
  screens).
- Hook `events`, for screens: `ClientScreenEvents::{opened, closed}` get the name of the
  screen, see Screens.
- Hook `build_view`: `WorldRenderEvents::build_view`. Hook `filter_input`:
  `ClientInputEvents::filter_input`. They run after the `#[hook]` handler, if there is one.

`keys::KeyMappingHelper::register_key_mapping(ids::KEY_TOGGLE)` returns a `KeyMapping`
with `is_down`, `was_just_pressed` and `take_clicks`.

### Registration

Registration is checked when the mod loads, and the mod is disabled with the message when
it fails: a listener on an event whose hook the manifest does not declare, a declared
hook with no handler or listener, a key mapping the manifest does not declare or that
belongs to another mod, and a contradicting phase ordering. An `Err` returned from
`register` fails it too. Listeners added after `register` returned are logged as
errors and dropped.

## HUD, tooltips and the player

`draw_hud` mods attach to a vanilla layer in `register`, like Fabric's
`HudElementRegistry`:

```rust,ignore
HudElementRegistry::attach_element_after(
    VanillaHudElements::FOOD_BAR,
    Identifier::new(ids::MOD_ID, "saturation"),
    |context| {
        if let Some(food) = context.layer_bounds(VanillaHudElements::FOOD_BAR) {
            context.fill(food.x, food.y, 4, 4, 0xFFFF_FFFF);
        }
    },
);
```

Layers are `HOTBAR`, `ARMOR_BAR`, `HEALTH_BAR`, `FOOD_BAR`, `AIR_BAR`,
`EXPERIENCE_BAR`, `CROSSHAIR`, `BOSS_BARS`, `EFFECTS`, `SCOREBOARD` and `VEHICLE_HEARTS`, with `attach_element_before` and `attach_element_after`. Coordinates are
gui units from the top-left corner of the screen; the client scales them. A layer the
client did not draw this frame (the food bar in creative, or under a mount) has no bounds
and takes no elements. `DrawContext` has `fill`, `blit`, `blit_region`, `draw_text`, and
`set_clip`. `hide_vanilla(layer)` stops the game drawing a layer this frame, so the element
replaces it. `Bounds::icon_offsets` carries the heart row's jitter and regeneration wave, so
an overlay can move with the hearts. `pomme_sdk::text::width(text)` is the width in gui
units of the game's font; a string not measured yet is estimated, and the game measures it and
draws the frame again, so the width is exact from the first frame shown. With the gui hidden
(F1) the game keeps only the elements that called `show_when_hidden()`
(`DrawContext::gui_hidden()` tells). A texture is `namespace:path`: when the namespace is the mod's id it is
`assets/<mod id>/<path>` of the package, else a resource of the game (for example
`minecraft:textures/gui/sprites/hud/food_full.png`). Elements of one side of a layer are
drawn by their registration order, then the chain order of the mods.

`ItemTooltipCallback::register(|stack, advanced, lines| ...)` appends to the tooltip of an
item stack: `lines.add(Component::literal("...").color(0xFF5555))` for text, and
`lines.add_block(width, height, |block| ...)` for a drawing (`fill`, `draw_text`,
`blit_region`). `stack` is an `ItemStack` (id, count and, for something edible, `food`
with its nutrition, saturation and effects).

`LocalPlayer::get()` is a read-only copy of the player for a mod that declares
`local_player`: health, food, saturation, armor, game mode, position, held items and effects.
Vanilla servers never send the food exhaustion, so `exhaustion_estimate` is the client's estimate:
it replays what vanilla adds (sprinting and swimming distance, jumping, attacks, breaking blocks,
damage, natural regeneration) and takes away at 4 as `FoodData.tick` does. It drifts when the
server does something the client cannot see. `PlayerControl::select_slot`, `say` and `command` (same mod, `local_player`) act as the
player between frames, a few per call; a mod cannot move the player or edit the inventory
beyond that (input filtering already rewrites movement).

Most things a mod changes are not hook return values: the host also offers imports a mod
calls from any hook, worker or lifecycle call, each checked against the hooks the manifest
declares and bounded per call. For the HUD and the tooltip they are
`hud::set_layer_hidden(layer, hidden)` and `hud::layer_hidden(layer)` (a hidden vanilla layer
stays hidden until the mod shows it, even from a `config-changed` call; it comes back when the
mod stops), `tooltip::add_text(text, color)` inside the `item_tooltip` call, and
`PlayerControl` and `text::width` below. The return value of a hook (`DrawContext::hide_vanilla`,
`TooltipLines`) stays as the other way to the same result. New capabilities are added as
imports first, and a hook result is widened only when the host needs the data in order.

A call draws at most 64 elements, 2048 operations in all, texts of 256 bytes, and a tooltip
gets 32 lines of 16 spans. The rest is dropped. The `appleskin` example (food values on
the bars and tooltips) uses all of it.

## Screens

A package may ship container layouts in `screens/<name>.json`, one menu per file. The
server opens the menu with its own screen packet; the client builds the screen from the
layout, so a mod needs no code for the slots:

```json
{
  "menu": "vault",
  "size": [176, 166],
  "title": [8, 6],
  "background": { "color": "#C6C6C6" },
  "slots": [
    { "x": 8, "y": 18, "columns": 9, "rows": 2 },
    { "x": 80, "y": 54, "take_only": true, "max_stack": 16 }
  ],
  "inventory": { "x": 8, "y": 84, "label": [8, 72] }
}
```

`menu` is `<mod id>:<name>` (the namespace may be left out). The container slots are
numbered group by group, row by row, from 0; the player's 27 main slots and then the
hotbar follow, as in a chest menu. `size` defaults to `[176, 166]`, `title` to `[8, 6]`
(`null` hides it) and `background` to the game's grey container panel; a background is
a `color` (`#RRGGBB` or `#AARRGGBB`) or a `texture` of `namespace:path` with a `uv`
region `[u, v, width, height]` and its `texture_size` (256 by 256 unless given). A slot
group may be `take_only` (nothing can be placed, like a result slot) and clamp its stacks
with `max_stack` (1 to 99). A group's `quick_move` lists where a shift click on its
slots sends the stack, in order: group indices and `"inventory"` (the default); `from_inventory:
false` keeps a shift click on the player's stack out of the group (at most 31 groups). Unknown fields, a menu of another namespace, a layout
without `inventory` and more than 256 container slots are refused, and the Mods screen
lists the file with the reason; the mod's other screens keep working. A bridge tells the
client which menu type the server numbered for the menu with
`registry::bind_menu("vault:vault", id)`, as `bind_block` does for blocks.

A mod with the `screens` hook adds to any screen, its own or the game's:

```rust,ignore
ScreenEvents::draw().register(|frame, ui| {
    if frame.is(screens::PAUSE_SCREEN) {
        ui.button("help", 4, 4, 80, 20, "Help");
    }
});
ScreenEvents::button_clicked().register(|screen, button| {
    if button == "help" {
        let _ = screens::open(Identifier::new(ids::MOD_ID, "help"));
    }
});
```

`frame.screen` names the screen: `minecraft:pause`, `minecraft:container` for the
game's own menus, the menu of a mod (`vault:vault`), or a screen the mod opened with
`screens::open`. On the game's own container screens `frame.container` is set: its
`menu` (`minecraft:chest`, `shulker_box`, `hopper`, `dispenser`, `crafting`, `furnace`,
`blast_furnace`, `smoker`, `anvil`, `enchantment`, `brewing_stand`, `crafter`, `smithing`,
`stonecutter`, `merchant`), the `title` and where the screen draws it (`title_x`, `title_y`), every slot (`index` of the menu, `x`, `y`, and
`inventory` for the player's own) and the `inventory` rectangle, all relative to the
panel, so a widget can sit beside a slot of any kind. Widgets are drawn over the screen, under the stack the player carries and its tooltip. A plain screen of a mod is the dimmed game with what the mod draws, so
the mod draws all of it; only its owner may open it (`ScreenError::NotYours`
otherwise) and `screens::close()` closes it. Coordinates are relative to the panel
`(frame.x, frame.y)` of `frame.w` by `frame.h`, which is the whole gui area for the pause
menu and plain screens. `ScreenUi` has `fill`, `blit`, `blit_region`, `draw_text` and
`button`; the game draws the buttons and reports a press by the id the mod gave. Every mod
with the hook is asked in chain order, each adding on top of the previous, and a call may
return 2048 operations in all and 64 buttons. `ClientScreenEvents::{opened, closed}` (hook
`events`) tell which screen opened and closed. `examples/vault` is a container with a
Sort button, a pause menu button and a screen of its own.

## Keybinds, settings and logging

Manifest `keybinds` are registered in Pomme's controls at load, under the manifest's
`category`, with `name` (or the id) as the label and `default` as the default key.
The player rebinds them there. Read one with `keys::held`, `keys::just_pressed` or
`keys::take_clicks` and an `ids::KEY_*` constant. The state is that of the start of the
frame, and `take_clicks` returns each press once.

Manifest `settings` have a `type` (`bool`, `int` and `float` with optional `min`
and `max`, plus an optional `step` that the Mods screen's slider moves by; `enum` with
`values`, `string` with `max_length`), a `default`, and an optional `label`,
`category` and `description` (shown as the tooltip in the Mods screen). Pomme reads them without running the mod and keeps the
player's values in `<profile>/config/<id>.json`. `ids::SETTING_*.get()` returns the
current value. When one changes, `config_changed` runs.

`pomme_sdk::{trace, debug, info, warn, error}` write to Pomme's log, tagged with the mod
id. A call over its line or size budget is cut.

## Frames

`frames_in` and `frames_out` show a mod every game-phase packet frame as the connection
reads it from the server and writes it to the server, in the server's wire version (the packet
id as a varint, then the fields). A function marked `#[frames(inbound)]` or
`#[frames(outbound)]` takes the frame's bytes and returns a `FrameVerdict`: `Pass`, `Drop`, or
`Replace(frames)` with any number of frames in its place. `pomme_sdk::frames::split_id` reads the
id. The connection runs on its own thread, so the handlers do not run on the main instance:
they run on a `frames` instance the host starts for the mod. It is the mod again with its own
memory, `register` does not run in it, and it talks to the main instance with `worker::post`.
Mods of the chain each get what the one before left. A mod that fails, or takes over two
seconds, lets the frame through; `frameTimeoutMs` in the manifest (1 to 30000) changes that
for the mod, and three misses in a row skip it for 30 seconds. Handlers marked
`#[frames(config_inbound)]` and `#[frames(config_outbound)]` see the configuration phase
the same way, in the server's wire version, before the game phase starts. A reload or turning
the mod off in the middle of a connection takes effect on the next frame. `examples/translator` splits,
renames and drops frames with made-up ids.

### Cost of the per-frame hooks

Measured in release on one core of a MetaCentrum node (`cargo test --release -p pomme-sdk
--test hook_cost -- --ignored --nocapture`), per call, with the example mods copied 1, 3 and
10 times on the hook:

| mods | draw_hud | item_tooltip | raw_input (1 mod x count) | frames_in | frames_out |
| ---- | -------- | ------------ | ------------------------- | --------- | ---------- |
| 1 | 3.4 us | 1.4 us | 0.8 us | 16.5 us | 16.8 us |
| 3 | 10.9 us | 4.4 us | 2.4 us | 54.0 us | 55.8 us |
| 10 | 26.7 us | 7.4 us | 7.8 us | 203.8 us | 218.9 us |

The cost is linear in the mods. The HUD, tooltip and raw input hooks stay under 0.05 ms with
ten mods, far inside a frame, so they have no extra budget. A frame filter costs about 20 us
a mod (the call crosses to the `frames` instance and back), which is 0.2 ms a packet with ten
mods on the connection thread, never the render thread. A burst of packets is therefore
bounded by the per-mod timeout and by skipping a mod after three misses, which already keep a
slow filter from stalling the connection; a per-packet budget would only matter for hundreds
of filters.

## Input, interaction, chat and sound

Four hooks let a mod see and cancel what the player does, with Fabric's names:

- `raw_input`: `ClientRawInputEvents::raw_input()` gets every `RawEvent` (key, text, mouse
  button, cursor, look delta, scroll, gamepad, focus, touch) before the game uses it. A
  finger is a `TouchEvent` (`id`, `phase` of started, moved, ended or cancelled, and the window
  pixel `x`, `y`): consuming its start keeps the whole finger from the game.
- `interaction`: `AttackBlockCallback`, `UseBlockCallback`, `PlaceBlockCallback`,
  `UseItemCallback`, `AttackEntityCallback` and `UseEntityCallback`, each `::event()`.
- `chat`: `ClientSendMessageEvents::{allow_chat, allow_command, modify_chat, modify_command}`,
  `ClientReceiveMessageEvents::{allow_game, allow_chat, modify_game, modify_chat}` (an `allow`
  listener returns `false` to cancel; a `modify` one changes the text) and
  `ClientCommandRegistrationCallback::event()`, whose registry takes
  `register(name, usage, |CommandContext { name, args }| -> Result<(), String>)`.
  `pomme_sdk::chat::feedback(text)` shows a line to the player only. A name is at most 32
  bytes, one mod holds at most 32 commands and a name two mods claim fails the second
  mod's registration. The host keeps 16 feedback lines per call and 64 queued.
- `sound`: `SoundEvents::play()` gets a `SoundEvent` it may change (volume is kept in 0..10,
  pitch in 0.5..2) and cancel.

Interaction, chat and sound events follow one protocol for every mod on the hook: the host
calls the chain in priority order, the first answer that is not `Pass` decides, and the mods
after it are told who cancelled but cannot change the verdict. `modify` events are the
exception, they hand the changed text on to the next mod. The host applies the decision once,
so a click cancelled by a mod sends no packet and a cancelled sound is never played.

Every event has `register`, `register_phase` and `register_cancelled`. A listener answers an
`ActionResult`: `Pass` goes on, and `Success`, `Consume` and `Fail` cancel (`is_cancel()`);
`Success` also swings the arm. The first mod of the chain to cancel wins. Every mod after it
is still called once, with the id of the mod that cancelled, but only through its
`register_cancelled` listeners (called as `(event, cancelled_by)`); what they return is ignored.
A mod that traps or is disabled counts as `Pass`. `modify` events hand the changed text to
the next mod of the chain. `examples/guard` uses all four hooks and `/guard on|off|status`.

## Several mods on one hook

Mods that declare the same hook run in a chain: each gets what the previous one
returned, so a frame an earlier mod cleared reaches the later mods cleared, and the last
mod to set a field of the view wins. The order is by priority, highest first:

```json
"priority": { "default": 0, "build_view": 100 }
```

A mod's priority for a hook is its entry for that hook, else `default`, else 0 (an
`i32`; a hook the mod does not declare is an error). Equal priorities run after the
mods the mod lists in `depends` or `suggests`, then by mod id, so the order is the same
on every machine. The player can pin an order or change a priority in
`<profile>/config/mod-order.json`, which wins over manifests:

```json
{ "order": ["freecam", "zoom"], "priority": { "zoom": { "default": 5, "build_view": -1 } } }
```

A file that does not parse is ignored with a warning. A required dependency (`depends`)
that is missing, out of range or in a cycle stops the mod from loading. A `suggests` entry
that is absent or out of range is ignored: it neither orders the mods nor gives access to
the other mod's state. A mod that traps leaves every chain and the others keep their order. Events are
observed only, except the hooks of Input, interaction, chat and sound, which can be cancelled. Mods unload in the reverse of the order they
registered in, and unloading a mod also unloads the mods that require it.

## API version

`pomme-api` in `depends` is the mod API the mod targets, a semver range over the version
of the `pomme:mods` WIT package (`pomme_mods::API_VERSION`, 1.0.0 today). An addition to the
API raises the minor number and a change that breaks mods raises the major number, so
`"1.*"` runs on every 1.x Pomme that has what the mod uses. A mod with a wasm entry that
omits `pomme-api`, or whose range excludes the running version, does not load and the Mods
screen shows why.

The package is still `pomme:mods@1.0.0` although the interfaces for interaction, chat,
sound, raw input (touch included), screens and frames were added after the first draft. No
Pomme has been released with a mod API, so nothing built against an earlier draft exists
outside development, and a version bump now would only record churn. Rebuild mods against
the SDK of the Pomme you run: a component's types must match the host's exactly, so a mod
built before a variant gained a case (`raw-event` gained `touch`) fails to instantiate. The
first release freezes 1.0.0. After it an addition (a new interface, function or hook) raises the minor number, and anything that
changes or removes what a 1.0 mod uses raises the major number, with the host loading the
versions it supports.

## Mobile

Mods are user wasm, so the device always compiles them at runtime and Cranelift ships in every build. On iOS, which forbids JIT, the host selects wasmtime's Pulley interpreter (`Config::target("pulley64")`). On Android it keeps native code. The `interpreter` feature of `pomme-mods` forces Pulley on any platform, which is how it is measured here.

Measured on a Linux desktop with `cargo test -p pomme-sdk -p pomme-mods --test engine_speed -- --ignored --nocapture`, with and without `--features pomme-mods/interpreter`:

| | native | Pulley |
|---|---|---|
| load of a small mod | 352 ms | 360 ms |
| `raw_input` call | 0.42 us | 3.1 us |
| `chat_received` call | 0.64 us | 5.1 us |
| test binary, stripped | 21.8 MB | 22.0 MB |

Pulley costs about 7 to 8 times more per call, which is far below a frame budget for event hooks. A mod doing heavy work every frame (Freecam's `build_view`, a bundled Opus encoder) has not been measured on a device. There is no size saving, because the compiler stays in the build to compile user wasm. A Pulley-only build without Cranelift would need mods precompiled ahead of time, which user-supplied wasm does not allow.

The file watcher is not started on mobile, so there is no hot reload there. The touch layout shows a button for every mod action, and finger events reach `raw_input` as `RawEvent::Touch`. A consumed touch start keeps that finger from the game.

Not verified: the cross-compile to Android and iOS (the build node has no NDK or Xcode, only a `--cfg mobile` check of pomme-client on Linux, which still stops in platform code (Vulkan surface, clipboard) that needs a real mobile target), and any run on a device.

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
- `/mod`: read only, the files of your package;
- `/picked`: read only, only with `files.pick` (see Capabilities).

`/data` and `/world` share one quota (256 MiB by default). A write past it fails with
the usual storage-full error and the mod keeps running. There are no environment
variables, arguments or stdin, and no sockets unless the mod declares a network capability (see
Capabilities). `println!` and `eprintln!` go to Pomme's log.

Each call into the mod has a fixed instruction budget and the mod has 64 MiB of memory.
A mod that traps, runs out of budget or returns an invalid view (non-finite numbers, fov
outside 0 to 180) is disabled until the game restarts, and its data stays.

## Capabilities

A mod lists what it wants in `"capabilities"` of `pomme.mod.json`. Declaring does not grant:
the player is asked the first time the mod uses one, and can revoke it later on the Mods
screen. A signature only changes how the prompt is worded; it never allows anything.

| Capability | What it gives | Prompt |
| --- | --- | --- |
| `network.server` | `std::net` TCP and UDP to the server the player joined, any port | once |
| `network.host` | `std::net` to any other host, and name lookups | per host name or address, remembered |
| `audio.playback` | `SoundSource`: positioned mono sources you push samples into, at the Voice volume | none |
| `audio.capture` | `Microphone`: samples from the game's microphone | once |
| `video.capture` | `Camera`: RGBA frames from the game's camera | once |
| `files.pick` | `request_pick` and `poll_pick`: a read-only copy of a file or folder the player picks, under `/picked/<n>` | none |

A call that is not allowed fails with `Error::Denied` (`error.is_denied()`), and a `std::net`
call with `PermissionDenied` (`pomme_sdk::capabilities::is_denied(&io_error)`). The failed call is
what makes the prompt appear, and nothing waits for the answer, so keep working without the
capability and try again later, for instance every few ticks. `Error::Unavailable` means the
game has no such device or no joined server, and `Error::Limit` and `Error::Invalid` are about
the arguments. The game opens the microphone, camera and file dialog, never the mod, and no
interface gives a mod the account token or session. A name is not resolved until the player
allowed that name; the grant of a name covers the addresses it resolves to. Taking a grant
back closes the connections it covered, with no restart. The prompt shows over the menus too,
for a mod that asks before a world is open. A machine with no microphone, camera or desktop
session (a server, CI) answers `Error::Unavailable`, also for `request_pick`.

Using an interface the manifest does not declare fails the load. The `capabilities` example
tries every interface once per tick and writes the outcome to `/data/result.txt`.

## Custom payloads

A mod with a companion server mod declares the server's namespace and the channel paths it
listens on, and the `ids::CHANNEL_*` constants are generated from them:

```json
"server": { "requires": true, "namespace": "copperworks", "channels": ["pipes", "ping"] }
```

```rust,ignore
ClientPlayNetworking::register_global_receiver(ids::CHANNEL_PIPES, |data| { /* bytes */ });
ClientPlayNetworking::send(ids::CHANNEL_PING, b"hello")?;
```

The client announces the declared channels with `minecraft:register`, in configuration and
in play, and `can_send` tells whether the server announced a channel too. Payloads sent
during a tick go out at the end of it, at most 64 per call and 32767 bytes each; a payload
from the server is at most 1 MiB. With `"requires": true` the mod is refused on a
connection where the server announced no channel under the namespace, or lacks one the mod
declares, and in singleplayer; the Mods screen names the check and the mod loads again after
the connection. A namespace belongs to one mod. The `payloads` example echoes a payload back reversed.

## State and workers

A mod declares blocks of typed fields the host owns under `state`, and writes them as a struct that
the compiler checks against the manifest:

```json
"state": [{ "name": "totals", "persist": true, "layout": [["ticks", "u64"], ["label", "bytes"]] }]
```

```rust,ignore
#[state]
struct Totals { ticks: u64, label: Vec<u8> }

Totals::update(|totals| totals.ticks += 1)?;
let now = Totals::read()?;
```

Fields are `bool`, integers, `f32`, `f64` and `Vec<u8>` (`bytes`, 64 KiB at most; 256 KiB per
segment). Each segment has its own lock; `update` runs its closure on a fresh copy again when another
instance wrote in between. A `persist` segment is saved under `config/<id>.state.json` and comes
back at the next start; after a layout change the fields with the same name and type are kept and the
rest start zero. A mod reads and writes the segments of a mod it requires, or suggests and finds in
range, by declaring the same struct with `#[state(owner = "copperworks", name = "totals")]`; the host
checks the layout and refuses any other mod. `"shared": "read-only"` in the manifest entry lets
those mods read the segment but not write it. A compile error for a missing or different manifest
entry prints the entry the struct needs. A persisted segment is flushed about once a second when it
changed (written to a temporary file, synced, then renamed), so a crash loses a second at most.
The `counter` and `reader` examples show both.

`workers` names extra instances of the mod, each on its own thread with its own memory, fuel and
wall-clock budget, for work that must not stall the tick. A worker that traps or overruns is started
again with a fresh instance (the message it died on is lost); it is only given up on, and the mod
disabled, after it fails four times within a minute. They share only state and messages:

```rust,ignore
#[worker(crunch)]
fn crunch(sender: &str, data: &[u8]) { /* runs on the worker thread */ }

#[worker(main)]
fn answer(sender: &str, data: &[u8]) { /* runs on the game thread, at the start of a tick */ }

pomme_sdk::worker::post("crunch", b"job")?;
```

Queues are bounded and a message is at most 1 MiB. Every call into a mod, in any instance, is cut off
by its fuel or after 500 ms of wall-clock time, whichever comes first, and a worker that traps or
overruns disables the whole mod.

## Hot reload

A mod can be replaced without leaving the game. Start the client with `--watch-mods`
(`cargo pomme run` does) and it reloads a mod when its package, a folder or a zip in
the profile's `mods` folder, has been quiet for 400 ms; the Reload button on a mod's
page in the Mods screen does the same. The package is read and compiled on another
thread, the new version then starts beside the running one and takes its place once it
has run `register` (and `join`, in a world). The old version hears `unload` last, so
anything it writes to shared state or files while unloading lands after what the new
version read in `register`.

- Kept: `/data` (open files are closed with the old instance), settings, the config
  file, grants, trust, the chain order and the call timings, and the payload connection
  state. A mod that was turned off, or waits for another, is only checked.
- Fresh: the instance (its globals, listeners and registered events), its workers (their
  queued messages are dropped) and its keybinds: what the keys had done is gone, the
  player's own bindings stay.
- State segments: a segment whose layout is unchanged keeps its bytes and revision; one
  whose layout changed keeps the fields that still exist (same name and type), or is
  zeroed when none does; new segments start as at load and removed ones go away.
- A failed reload keeps the old version running and says why on the Mods screen: a package
  that cannot be read, a changed id, a module that does not compile, a version the
  mods that depend on it do not accept, a failed `register`.
- A mod that failed to load starts at the next reload of its package.
- A reload that changes the payload channels a mod uses takes effect at the next
  connection. Dynamic blocks keep their ids across a reload while their properties do
  not change, and otherwise keep the old properties until a rejoin (the host side is
  `BlockDefinitions::reload_blocks`; no mod can register blocks yet).
- Not reloaded: the images a mod drew before are loaded again the next time it draws
  them; a new package dropped into the folder is found at the next start.

## Tests

```sh
just mod-sdk-test
```

runs the compile-fail tests for the macros and integration tests that build the examples
(`freecam`, `appleskin`, `capabilities`, `payloads`, `pipes`, `bridge`, `vault`, `counter`, `reader`, `guard` with `observer`, and `events` with feature-gated broken registrations) for `wasm32-wasip2` and
load them into the real mod host, plus `cargo pomme`'s tests: `new`, `pack` with a key, and loading the zip
with its signature checked, the `run` loop against a fake client, and `tests/reload.rs`, which reloads the counter and freecam examples.

## Blocks

A block that needs code declares `cache` in its `blocks/<id>.json` and the `block_cache`
hook in the manifest. The cache lists the values the renderer reads for each position
and what makes them stale:

```json
"cache": {
  "fields": [
    { "name": "arms", "type": "u8", "max": 63 },
    { "name": "glow", "type": "bool" },
    { "name": "mode", "type": "enum", "values": ["plain", "ribbed"], "default": "plain" }
  ],
  "invalidate_on": ["neighbour"]
}
```

`mod_main!` reads the folder next to the manifest and generates `blocks::<id>::State`, a
struct with those fields (an enum per `enum` field), so a handler cannot return values the
block does not declare. `#[block(<id>)]` marks the handler. It runs on the game thread
when the block is placed, its chunk loads, or a neighbour or the block entity changes, as
`invalidate_on` says:

```rust,ignore
#[block(pipe)]
fn pipe(query: &BlockQuery) -> State {
    let above = query.neighbour(Face::Up);
    State { glow: above.is_some_and(|b| b.is("redstone_lamp")), ..State::default() }
}
```

A block file's `sounds` names the vanilla block whose sounds it makes; `sound_events` overrides
them with events of the mod's `sounds.json` (`volume`, `pitch`, and `break`, `step`, `place`,
`hit`, `fall`, where an empty event is silent), and `tags` lists the block tags the block is in on
the player's client (`minecraft:climbable`), read where the client reads tags.

`BlockQuery` gives the position, the block's properties, the six neighbours and the 20
diagonal ones (`diagonal([dx, dy, dz])`; `None` where the column is not loaded) and the block entity's data as JSON. Until the answer arrives the
block draws with the defaults of the block file, and its chunk is remeshed when a value
differs. A block with a cache and no handler fails the load; a cache without the hook is
a build error. A block's collision, outline, light and light dampening read its own state,
unless a rule of `shapes` matches a cached value too: `{ "when": { "glow": "true" }, "light": 12 }`
gives the light engine the emission of that cache combination, and `light_dampening` its opacity.
Limits: 8 fields, 4096 combinations per block.

### Animated models

A block with a cache can be drawn by a model that moves with its cached values, in place of a block
model. `entity_model` in the block file names a file of `assets/<mod id>/entity_models/<name>.json`
and the animations that read the cache:

```json
"entity_model": {
  "model": "rotor",
  "animations": [
    { "part": "arm", "motion": "angle", "axis": "x", "field": "tilt", "per_value": 15 },
    { "part": "blades", "motion": "spin", "axis": "y", "field": "speed", "per_value": 90 }
  ]
}
```

The model file lists `parts`, each with a `name`, a `pivot` and `rotation` (degrees) it turns on and
`cubes` (`origin` and `size` in pixels from the pivot, y up, and the `uv` corner of the cube in the
texture, `mirror` to flip it), plus the `texture` (a PNG under `assets/<mod id>/`) and its
`texture_size`. A part has at most 64 cubes and a model at most 32 parts. A block's coordinates run
from 0 to 16 pixels, with the model's origin at the block's smallest corner.

An animation moves one part by a cached value, a flag as 0 or 1, a number as itself, an enum as its
position in `values`: `angle` turns it by `per_value` degrees for each step of the value, `spin` by
`per_value` degrees per second for each step, and `offset` moves it by `per_value` pixels along the
axis. The block still needs a block model for its particles and its item: give it one without
`elements`. The model is drawn for the blocks within 64 blocks, lit like a block entity, and does not
turn with a `facing` property. `examples/pipes` has a rotor block whose handler sets the tilt and the
speed.

### Drops

`"drops": "self"` or a list such as `[{ "item": "ruby", "count": [1, 3] }, { "item": "minecraft:stick" }]`
declares what a block drops when it is broken (`count` is a number or a smallest and largest, from 1
to 64; an item without a namespace is one of the mod's). The client does not drop anything: the
server that has the block decides. `cargo pomme pack` therefore also writes
`target/pomme/<id>-<version>-loot.zip`, a data pack with one loot table per block with drops
(`data/<mod id>/loot_table/blocks/<block>.json`, in the format of a 26.3 server, `pack_format` 121), for
the server's owner to install next to the mod that adds the block to the server. The bridge declares
the same names to the client, so a dropped stack of a mod item draws with the item's model once
the server's id of the item is bound. The singleplayer server is vanilla only: it has no mod blocks,
so there is nothing to drop there.

## Bridges

A mod with `"bridge": true` may bind the blocks of other mods to the state ids a server gave
them. A bridge speaks its loader's protocol through custom payloads (declare the channels
under `server`) and calls `registry::bind_block(block, first_state, &[("axis", &["x", "y", "z"])])`
for each block it learns, with the server's property layout. The client compares that layout
with the mod's `blocks/<id>.json`: when the names, values or order differ, the mod's block is
refused for the connection and the Mods screen names the mod and the block. A block no mod
declares is ignored, and a block that is never bound stays unavailable. Bindings are
dropped when the connection ends. Content mods list the bridge under `depends`.
`examples/bridge` is a bridge for a test server that sends `bridge:sync` lines.

`pomme_sdk::loader` reads the registry sync of the two loaders, and `examples/fabric-bridge` and
`examples/neoforge-bridge` are one-line bridges around it (`loader::fabric::install()`,
`loader::neoforge::install()`; copy the manifest's `server` channels). Fabric's `fabric:registry/sync`
(26.x) and `fabric:registry/sync/direct` (1.20.5 to 1.21.x, in slices) and NeoForge's
`neoforge:frozen_registry_sync_start`, `neoforge:frozen_registry` and
`neoforge:frozen_registry_sync_completed` give each block, item and menu its raw id, and the bridge
binds the ones an installed mod declares. Neither loader sends state ids, so a block's first
state is the number of states of the blocks before it: the client's own blocks (`registry::state_counts()`)
are counted, and a server block the client has no mod for makes the mod blocks after it unplaceable
(the log names the first). Neither sync carries property layouts either, so a bridge binds the
layout the installed mod declares (`registry::declared_layout`), and the client's layout check cannot
catch a server whose block differs. Fabric's server waits for the answer on
`fabric:registry/sync/complete`, which the bridge sends even for a sync it cannot read.

## Items

A mod declares items in `items/<id>.json`: `name` (default: the title-cased id), `texture` or
`model` (an item model of the mod's assets) or `block` (the item draws as that block),
`stack_size` (1 to 99), `durability`, `rarity` (`common`, `uncommon`, `rare`, `epic`),
`tooltip` lines and `creative_tab`. A block file with `"item": false` has no block item;
otherwise each block gets one named like it. Mod items are stacks of a carrier item with the mod's
components over it, so inventories, the hotbar, the creative tabs and tooltips treat them like
any other stack. Their ids are `<mod>:<id>`, which `UseItemEvent.item` and tooltip callbacks see.

A server only knows the items of its own mods, so a bridge calls `registry::bind_item(item, id)`
with the server's item id for each one it learns (`registry::bound_items()` lists them). An item
bound to a vanilla id or to an id another mod item holds is refused for the connection, and the Mods
screen names the mod and the item. An item that is never bound cannot be held on a server.
`examples/gems` declares two items and a block item and reacts to them with a use callback and a
tooltip line; the bridge example binds items from `item <name> <id>` sync lines.

## Not yet

The 13 blocks whose
`canBeReplaced` differs from the default (a click on one still places next to it for mods).