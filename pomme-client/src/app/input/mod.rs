//! Physical input state, logical action metadata, and persistent key bindings.
//!
//! Key bindings serialize action IDs to arrays of physical input IDs, for
//! example `"key.jump": ["key.keyboard.space", "key.gamepad.south"]`.
//! The Key Binds screen edits these settings using limited input capture.
use std::collections::{HashMap, HashSet};

use gilrs::ff::{BaseEffect, Effect, EffectBuilder, Repeat, Replay};
use gilrs::{Button, GamepadId, Gilrs};
use pomme_mods::{Hook, ModHost, ModInput};
use winit::event::{ElementState, KeyEvent, Modifiers, MouseButton, MouseScrollDelta, Touch};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

use self::touch::{MAX_MOD_BUTTONS, TouchControls, TouchLayout, TouchOutput};
use crate::app::TICK_RATE_MS;
use crate::app::mod_input::RawInputGate;
use crate::app::phases::AppPhase;
use crate::app::state_slot::StateSlot;

pub mod action;

pub mod controls;
pub mod input_key;
pub mod key_bindings;
mod metadata;
pub mod touch;

pub use action::{Action, DynamicActionDef, DynamicActionHandle, KeybindCategory, RegisterError};
pub use controls::ControlOptions;
pub use input_key::InputKey;
pub use key_bindings::{KeyBindings, KeybindTarget};
pub use metadata::{ActionId, BindingMetadata, DisplayText, ModActionId, NOT_BOUND, StringId};

/// Left-stick deflection past which a direction counts as a digital press.
pub const STICK_MOVEMENT_THRESHOLD: f32 = 0.25;

/// Convert gilrs left-stick axes into vanilla movement axes: X is `xxa`
/// (positive left, negative right) and Y is `zza` (positive forward).
pub(crate) fn gamepad_movement_axes(analog: glam::Vec2) -> glam::Vec2 {
    glam::vec2(-analog.x, analog.y)
}

/// Value in milliseconds for how long the controller should rumble to be only
/// an "instant".
pub const SHORT_RUMBLE_TIME: u32 = 5;

pub struct InputState {
    pub raw_gate: RawInputGate,
    pub key_bindings: KeyBindings,
    /// The Controls screen's options, as the menu holds them.
    pub controls: ControlOptions,
    toggle_keys: controls::ToggleKeys,
    pressed: HashSet<KeyCode>,
    modifiers: Modifiers,
    /// Ctrl held by a harness `press`, for one frame.
    #[cfg(feature = "test-harness")]
    harness_ctrl: bool,
    /// Shift held by harness `modifiers` until the next.
    #[cfg(feature = "test-harness")]
    harness_shift: bool,
    /// A harness `press` waiting for the next frame: the key, Ctrl, and
    /// whether a focused screen also takes it.
    #[cfg(feature = "test-harness")]
    harness_press: Option<(KeyCode, bool, bool)>,
    /// The key a harness `press` released last frame, for the in-game release
    /// handling.
    #[cfg(feature = "test-harness")]
    harness_released: Option<KeyCode>,
    /// The key a harness `key_up` let go, for the same handling.
    #[cfg(feature = "test-harness")]
    harness_key_up: Option<KeyCode>,
    /// The key a harness `key_down` pressed, which stays just pressed into
    /// the next frame as a real press would, since the harness runs after
    /// the frame's update.
    #[cfg(feature = "test-harness")]
    harness_key_down: Option<KeyCode>,
    /// Harness `mouse_down` buttons and whether a `mouse_up` came, kept
    /// into the next frame for the same reason.
    #[cfg(feature = "test-harness")]
    harness_mouse: (HashSet<MouseButton>, bool),
    /// Harness `text` waiting for the next frame.
    #[cfg(feature = "test-harness")]
    harness_text: Option<String>,
    mouse_delta: (f64, f64),
    cursor_captured: bool,
    touch: TouchControls,
    selected_slot: u8,
    left_click: ClickState,
    right_click: ClickState,
    cursor_pos: (f32, f32),
    cursor_moved: bool,
    menu_scroll: f32,
    menu_scroll_x: f32,
    /// A focused text field (anvil rename, creative search) is capturing
    /// keyboard input this frame: letter/digit hotkeys must type, not act.
    pub text_capture: bool,
    /// A screen (a container, the pause menu, the death screen, the title
    /// screens) is open: it consumes hotbar digits and the drop/swap keys,
    /// like vanilla screens do.
    menu_capture: bool,
    /// The player is a spectator: digits drive the spectator menu instead of
    /// the carried slot, and middle click is `key.spectatorHotbar`.
    pub spectator: bool,
    /// Digit presses queued for the spectator menu, drained per tick like the
    /// click counts (vanilla routes them in `handleKeybinds`).
    spectator_slot_presses: Vec<u8>,
    /// Keys pressed since the last `end_frame`, including OS key repeats:
    /// vanilla dispatches GLFW repeats to screens and debug chords.
    just_pressed: HashSet<KeyCode>,
    mouse_buttons_down: HashSet<MouseButton>,
    /// The mouse buttons whose mappings are down, where `mouse_buttons_down`
    /// is the buttons themselves.
    mouse_keys_down: HashSet<MouseButton>,
    mouse_buttons_just_pressed: HashSet<MouseButton>,
    /// A mouse button went up since the last `end_frame`.
    mouse_just_released: bool,
    gamepad_buttons_just_pressed: HashSet<(GamepadId, Button)>,
    /// Per-action press counters mirroring vanilla `KeyMapping.click`, so a
    /// key repeating faster than the tick rate still fires once per press.
    click_counts: HashMap<Action, u32>,
    /// Ordered key/char events for focused text fields, mirroring vanilla's
    /// `keyPressed` + `charTyped` callback pair. Drained once per frame by
    /// whichever screen owns the focused field.
    text_events: Vec<crate::ui::text_edit::TextInputEvent>,
    binding_capture: bool,
    binding_presses: Vec<InputKey>,
    // Keep captured keys/buttons suppressed until release, even if capture
    // ended on the preceding frame (notably F3's release-triggered shortcut).
    binding_keys_down: HashSet<KeyCode>,
    binding_gamepad_buttons_down: HashSet<(gilrs::GamepadId, Button)>,
    enter_pressed: bool,
    escape_pressed: bool,
    tab_pressed: bool,
    f5_pressed: bool,
    up_pressed: bool,
    down_pressed: bool,
    page_up_pressed: bool,
    page_down_pressed: bool,
    gamepad_manager: Option<Gilrs>,
    weak_rumble_effect: Option<Effect>,
    strong_rumble_effect: Option<Effect>,
    active_gamepad_id: Option<GamepadId>,
    gamepad_used_at: std::time::Instant,
    recent_actions: HashMap<Action, bool>,
    touch_actions_down: HashSet<Action>,
    /// Touch taps' releases, held back until the presses have been read.
    tap_releases: Vec<Action>,
    /// Mod actions pressed since `clear_just_pressed_actions`, like
    /// `recent_actions` but keyed by the live registry id.
    dynamic_just_pressed: HashSet<ModActionId>,
    /// Mod actions a touch tap pressed, kept down until its release, like
    /// `touch_actions_down`.
    dynamic_touch_down: HashSet<ModActionId>,
    dynamic_tap_releases: Vec<ModActionId>,
    /// Mod actions' queued presses, like `click_counts`.
    dynamic_click_counts: HashMap<ModActionId, u32>,
    /// What a mod's `filter_input` left of this tick's keys, read in place of
    /// the live keys by every consumer of the tick.
    held: Option<HeldOverride>,
    /// A mod blocks the held slot from changing.
    slot_locked: bool,
}

/// The keys a mod changed for one tick, and the actions it consumed.
#[derive(Clone, Copy)]
struct HeldOverride {
    movement: Option<PlayerInputState>,
    consumed: ConsumedActions,
    lock_hotbar: bool,
}

/// What the player does besides moving, as one tick reads it: held or pressed
/// since the last tick.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct PlayerActions {
    pub attack: bool,
    pub use_item: bool,
    pub drop: bool,
    pub swap_hands: bool,
}

impl PlayerActions {
    fn of(input: &InputState) -> Self {
        let acts = |action| input.performing_action(action) || input.pending_clicks(action) > 0;
        Self {
            attack: acts(Action::Destroy),
            use_item: acts(Action::Use),
            drop: acts(Action::DropItem),
            swap_hands: acts(Action::SwapOffhand),
        }
    }

    /// What `self` had that `after` no longer has: the mod took it.
    fn consumed_by(self, after: Self) -> ConsumedActions {
        ConsumedActions(Self {
            attack: self.attack && !after.attack,
            use_item: self.use_item && !after.use_item,
            drop: self.drop && !after.drop,
            swap_hands: self.swap_hands && !after.swap_hands,
        })
    }
}

/// The actions a mod's filter took from the tick: the game must not see them.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct ConsumedActions(PlayerActions);

impl ConsumedActions {
    pub const fn attack(self) -> bool {
        self.0.attack
    }

    pub const fn use_item(self) -> bool {
        self.0.use_item
    }

    pub const fn drop(self) -> bool {
        self.0.drop
    }

    pub const fn swap_hands(self) -> bool {
        self.0.swap_hands
    }
}

/// One frame's player input, before it reaches the player and the view: the
/// movement the player packet carries and the look the player turns by. The
/// two are read separately, so a later filter can drop one and keep the other.
#[derive(Default, Clone, Copy, PartialEq)]
pub struct InputFrame {
    movement: PlayerInputState,
    look: LookDelta,
    actions: PlayerActions,
    lock_hotbar: bool,
}

impl InputFrame {
    /// The tick's movement keys and stick, with no look yet.
    pub fn from_input(input: &InputState) -> Self {
        let analog_move = input.analog_movement_axes().unwrap_or(glam::Vec2::ZERO);
        Self {
            movement: player_input_state(
                input,
                analog_move,
                input.performing_action(Action::Sprint),
            ),
            look: LookDelta::default(),
            actions: PlayerActions::of(input),
            lock_hotbar: false,
        }
    }

    pub fn movement(&self) -> &PlayerInputState {
        &self.movement
    }

    /// Fills the movement half from the input the tick is allowed to read.
    pub fn set_movement(&mut self, input: &InputState) {
        let fresh = Self::from_input(input);
        self.movement = fresh.movement;
        self.actions = fresh.actions;
        self.lock_hotbar = false;
    }

    /// Adds this frame's look, in the units `Entity.turn` adds.
    pub fn set_look(&mut self, look: LookDelta) {
        self.look = look;
    }

    pub fn to_mod(self) -> ModInput {
        let m = &self.movement;
        ModInput {
            forward: m.forward,
            backward: m.backward,
            left: m.left,
            right: m.right,
            jump: m.jump,
            sneak: m.shift,
            sprint: m.sprint,
            look_yaw: self.look.y_rot_deg,
            look_pitch: self.look.x_rot_deg,
            attack: self.actions.attack,
            use_item: self.actions.use_item,
            drop: self.actions.drop,
            swap_hands: self.actions.swap_hands,
            lock_hotbar: self.lock_hotbar,
        }
    }

    pub fn filter(&mut self, mods: &mut ModHost) {
        if mods.wants(Hook::FilterInput) {
            let mut input = self.to_mod();
            mods.filter_input(&mut input);
            self.apply_mod(input);
        }
    }

    pub fn apply_mod(&mut self, input: ModInput) {
        self.movement = PlayerInputState {
            forward: input.forward,
            backward: input.backward,
            left: input.left,
            right: input.right,
            jump: input.jump,
            shift: input.sneak,
            sprint: input.sprint,
        };
        self.look = LookDelta::new(input.look_yaw, input.look_pitch);
        self.actions = PlayerActions {
            attack: input.attack,
            use_item: input.use_item,
            drop: input.drop,
            swap_hands: input.swap_hands,
        };
        self.lock_hotbar = input.lock_hotbar;
    }

    /// Runs the mods' filter over what `input` holds, and makes `input`
    /// answer with what is left, so the movement, the jump, the sneak, the
    /// clicks and the packet all see the same keys. Returns the actions the
    /// mods took, for the tick to leave unhandled.
    pub fn filter_and_hold(
        &mut self,
        mods: &mut ModHost,
        input: &mut InputState,
    ) -> ConsumedActions {
        self.set_movement(input);
        let before = (self.movement, self.actions);
        self.filter(mods);
        let consumed = before.1.consumed_by(self.actions);
        input.hold(HeldOverride {
            movement: (self.movement != before.0).then_some(self.movement),
            consumed,
            lock_hotbar: self.lock_hotbar,
        });
        consumed
    }

    /// Takes the frame's look for whoever turns by it, once. A host filter
    /// replaces it with `set_look` before this call; the player then turns by
    /// whatever it left, and the view reads the player's look afterwards.
    pub fn take_look(&mut self) -> LookDelta {
        std::mem::take(&mut self.look)
    }
}

/// A frame's look turning, already scaled by sensitivity and the invert
/// options: exactly the deltas `Entity.turn` adds to (yaw, pitch).
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct LookDelta {
    y_rot_deg: f32,
    x_rot_deg: f32,
}

impl LookDelta {
    pub const fn new(y_rot_deg: f32, x_rot_deg: f32) -> Self {
        Self {
            y_rot_deg,
            x_rot_deg,
        }
    }

    pub const fn y_rot_deg(self) -> f32 {
        self.y_rot_deg
    }

    pub const fn x_rot_deg(self) -> f32 {
        self.x_rot_deg
    }
}

impl std::ops::Add for LookDelta {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(
            self.y_rot_deg + other.y_rot_deg,
            self.x_rot_deg + other.x_rot_deg,
        )
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct PlayerInputState {
    forward: bool,
    backward: bool,
    left: bool,
    right: bool,
    jump: bool,
    shift: bool,
    sprint: bool,
}

pub fn player_input_state(
    input: &InputState,
    analog_move: glam::Vec2,
    sprint_key_down: bool,
) -> PlayerInputState {
    PlayerInputState {
        forward: input.action_held(Action::Forward) || analog_move.y > STICK_MOVEMENT_THRESHOLD,
        backward: input.action_held(Action::Backward) || analog_move.y < -STICK_MOVEMENT_THRESHOLD,
        left: input.action_held(Action::StrafeLeft) || analog_move.x > STICK_MOVEMENT_THRESHOLD,
        right: input.action_held(Action::StrafeRight) || analog_move.x < -STICK_MOVEMENT_THRESHOLD,
        jump: input.performing_action(Action::Jump),
        shift: input.performing_action(Action::Sneak),
        sprint: sprint_key_down,
    }
}

impl PlayerInputState {
    /// Vanilla `LocalPlayer.tick`'s `input.jump() || autoJumping`.
    pub fn with_jump(mut self, jump: bool) -> Self {
        self.jump |= jump;
        self
    }
}

pub fn serverbound_player_input(state: &PlayerInputState) -> pomme_protocol::serverbound::Input {
    pomme_protocol::serverbound::Input {
        forward: state.forward,
        backward: state.backward,
        left: state.left,
        right: state.right,
        jump: state.jump,
        shift: state.shift,
        sprint: state.sprint,
    }
}

#[derive(Default)]
pub struct ClickState {
    held: bool,
    just_pressed: bool,
    just_released: bool,
}

impl ClickState {
    fn set(&mut self, pressed: bool) {
        self.held = pressed;
        if pressed {
            self.just_pressed = true;
        } else {
            self.just_released = true;
        }
    }
}

impl InputState {
    pub fn new() -> Self {
        let controller_manager = match Gilrs::new() {
            Ok(gilrs) => Some(gilrs),
            Err(err) => {
                tracing::warn!("Controller support disabled: failed to initialize gilrs: {err}");
                None
            }
        };
        Self::with_controller(controller_manager)
    }

    /// Neutral input (no keys, cursor released) for ticking while a menu is
    /// open. Never reads the controller, so it skips gilrs initialization.
    pub fn released() -> Self {
        Self {
            cursor_captured: false,
            ..Self::with_controller(None)
        }
    }

    fn with_controller(mut gamepad_manager: Option<Gilrs>) -> Self {
        // `Weak`/`Strong` pick the motor, not the intensity, so the weak motor
        // at a higher `magnitude` is intentional.
        let (weak_effect, strong_effect) = match gamepad_manager.as_mut() {
            Some(manager) => (
                build_rumble_effect(
                    manager,
                    gilrs::ff::BaseEffectType::Weak { magnitude: 60_000 },
                    gilrs::ff::Ticks::from_ms(SHORT_RUMBLE_TIME),
                ),
                build_rumble_effect(
                    manager,
                    gilrs::ff::BaseEffectType::Strong { magnitude: 30_000 },
                    gilrs::ff::Ticks::from_ms(TICK_RATE_MS + 50),
                ),
            ),
            None => (None, None),
        };

        Self {
            raw_gate: RawInputGate::default(),
            key_bindings: KeyBindings::default(),
            controls: ControlOptions::default(),
            toggle_keys: controls::ToggleKeys::default(),
            pressed: HashSet::new(),
            modifiers: Modifiers::default(),
            #[cfg(feature = "test-harness")]
            harness_ctrl: false,
            #[cfg(feature = "test-harness")]
            harness_shift: false,
            #[cfg(feature = "test-harness")]
            harness_press: None,
            #[cfg(feature = "test-harness")]
            harness_released: None,
            #[cfg(feature = "test-harness")]
            harness_key_up: None,
            #[cfg(feature = "test-harness")]
            harness_key_down: None,
            #[cfg(feature = "test-harness")]
            harness_mouse: Default::default(),
            #[cfg(feature = "test-harness")]
            harness_text: None,
            mouse_delta: (0.0, 0.0),
            cursor_captured: true,
            touch: TouchControls::default(),
            selected_slot: 0,
            left_click: ClickState::default(),
            right_click: ClickState::default(),
            cursor_pos: (0.0, 0.0),
            cursor_moved: false,
            menu_scroll: 0.0,
            menu_scroll_x: 0.0,
            text_capture: false,
            menu_capture: false,
            spectator: false,
            spectator_slot_presses: Vec::new(),
            just_pressed: HashSet::new(),
            mouse_buttons_down: HashSet::new(),
            mouse_keys_down: HashSet::new(),
            mouse_buttons_just_pressed: HashSet::new(),
            mouse_just_released: false,
            gamepad_buttons_just_pressed: HashSet::new(),
            click_counts: HashMap::new(),
            text_events: Vec::new(),
            binding_capture: false,
            binding_presses: Vec::new(),
            binding_keys_down: HashSet::new(),
            binding_gamepad_buttons_down: HashSet::new(),
            enter_pressed: false,
            escape_pressed: false,
            tab_pressed: false,
            f5_pressed: false,
            up_pressed: false,
            down_pressed: false,
            page_up_pressed: false,
            page_down_pressed: false,
            gamepad_manager,
            weak_rumble_effect: weak_effect,
            strong_rumble_effect: strong_effect,
            active_gamepad_id: None,
            gamepad_used_at: std::time::Instant::now(),
            recent_actions: HashMap::new(),
            touch_actions_down: HashSet::new(),
            tap_releases: Vec::new(),
            dynamic_just_pressed: HashSet::new(),
            dynamic_touch_down: HashSet::new(),
            dynamic_tap_releases: Vec::new(),
            dynamic_click_counts: HashMap::new(),
            held: None,
            slot_locked: false,
        }
    }

    pub(crate) fn update(&mut self, phase: &mut StateSlot<AppPhase>, mods: &mut ModHost) -> bool {
        let events: Vec<gilrs::Event> = match self.gamepad_manager.as_mut() {
            Some(manager) => std::iter::from_fn(|| manager.next_event()).collect(),
            None => Vec::new(),
        };
        for event in &events {
            if self.raw_gate.delivers_gamepad(mods, event.id, &event.event) {
                self.on_gamepad_event(event);
            }
        }
        let held = self
            .touch
            .tick(std::time::Instant::now(), phase.get().world_has_pointer());
        self.apply_touch(held);

        if self.binding_capture {
            return false;
        }

        let mut should_apply_cursor_grab = false;

        phase.transition(|mut app| {
            if let AppPhase::InGame {
                gfx,
                connection,
                game,
                ..
            } = &mut app
            {
                // A dialog (or the confirm screen over it) is a screen, and
                // vanilla runs no key mapping while one is up.
                if self.action_just_pressed(Action::ToggleInventory) && !game.dialog_open() {
                    if game.creative_inventory_open
                        || game.open_container.is_some()
                        || game.inventory_open
                    {
                        game.close_inventory();
                        should_apply_cursor_grab = true;
                    } else if !game.paused
                        && !game.dead
                        && !game.full_screen_open()
                        && game.mod_screen.is_none()
                        && game.player.game_mode != 3
                        && !game.chat.is_open()
                        && game.game_mode_switcher.is_none()
                    {
                        game.open_inventory();
                        should_apply_cursor_grab = true;
                    }

                    self.recent_actions.remove(&Action::ToggleInventory);
                }
                if self.action_just_pressed(Action::OpenMenu) && !game.dialog_open() {
                    if game.chat.is_open() {
                        // ChatScreen consumes Escape before the game-level
                        // pause action: link confirmation, then suggestions,
                        // then the chat screen itself.
                        should_apply_cursor_grab = game.escape_chat();
                    } else if game.game_mode_switcher.is_some() {
                        // Esc cancels the F3+F4 switcher without applying.
                        game.game_mode_switcher = None;
                        should_apply_cursor_grab = true;
                    } else if game.sign_editor.is_some() {
                        game.close_sign_editor(&connection.packet_tx);
                        should_apply_cursor_grab = true;
                    } else if game.mod_screen.is_some() {
                        game.mod_screen = None;
                        should_apply_cursor_grab = true;
                    } else if game.chunk_load_bench.is_some() {
                        // Cancel a running benchmark instead of opening the
                        // menu; update_game restores the render distance next
                        // frame.
                        game.chunk_load_abort = true;
                        should_apply_cursor_grab = true;
                    } else if let Some(win) = &mut game.win_screen {
                        // `WinScreen.onClose`: respawns.
                        win.close();
                    } else if !game.dead && !game.full_screen_open() && !game.options_from_game {
                        use crate::ui::pause::PauseScreen;
                        if game.inventory_open || game.open_container.is_some() {
                            if !game
                                .recipe_book_ui
                                .close_for_escape(&mut game.recipe_book, &connection.packet_tx)
                            {
                                game.close_menu();
                            }
                        } else if game.paused {
                            // Step back through the benchmark sub-screens;
                            // close the menu from the main screen.
                            match game.pause_screen {
                                PauseScreen::ChunkLoader => {
                                    game.pause_screen = PauseScreen::Benchmark
                                }
                                PauseScreen::Benchmark => game.pause_screen = PauseScreen::Main,
                                PauseScreen::Main | PauseScreen::Hidden => game.paused = false,
                            }
                        } else {
                            game.paused = true;
                            game.pause_screen = PauseScreen::Main;
                        }

                        should_apply_cursor_grab = true;
                    }

                    self.recent_actions.remove(&Action::OpenMenu);
                }
                if self.action_just_pressed(Action::Close) && !game.dialog_open() {
                    if !game.dead
                        && !game.full_screen_open()
                        && (game.inventory_open || game.open_container.is_some())
                    {
                        game.close_menu();
                        should_apply_cursor_grab = true;
                    }

                    // Same order as Escape: modal, then suggestions, then chat.
                    if game.chat.is_open() {
                        should_apply_cursor_grab |= game.escape_chat();
                    }

                    self.recent_actions.remove(&Action::Close);
                }
                if self.action_just_pressed(Action::ChangePerspective) {
                    if !game.full_screen_open() {
                        let was_first_person = gfx.renderer.is_first_person();
                        gfx.renderer.cycle_camera_mode();
                        let first_person = gfx.renderer.is_first_person();
                        if first_person != was_first_person {
                            let camera = game.spectated().map(|e| e.entity_type);
                            game.check_spectator_effect(camera.filter(|_| first_person));
                        }
                    }

                    self.recent_actions.remove(&Action::ChangePerspective);
                }
                if self.action_just_pressed(Action::OpenChat) {
                    if game.recipe_book_ui.focus_search_from_chat_key(
                        &game.recipe_book,
                        game.recipe_book_screen_active(),
                    ) {
                        // Vanilla `keyChat` focuses an open recipe book's
                        // search.
                        self.text_capture = true;
                    } else if !game.paused
                        && !game.full_screen_open()
                        && !game.gui_open()
                        && !game.chat.is_open()
                    {
                        game.chat.open(
                            crate::ui::chat::ChatMethod::Message,
                            game.command_tree.as_deref(),
                        );
                        // The frame flag is written at end of update; set it
                        // now so keys later in this same event batch already
                        // type.
                        self.text_capture = true;
                        should_apply_cursor_grab = true;
                    }

                    self.recent_actions.remove(&Action::OpenChat);
                }
                if self.action_just_pressed(Action::OpenCommands) {
                    if !game.paused
                        && !game.full_screen_open()
                        && !game.gui_open()
                        && !game.chat.is_open()
                    {
                        game.chat.open(
                            crate::ui::chat::ChatMethod::Command,
                            game.command_tree.as_deref(),
                        );
                        self.text_capture = true;
                        should_apply_cursor_grab = true;
                    }

                    self.recent_actions.remove(&Action::OpenCommands);
                }
            }

            app
        });

        should_apply_cursor_grab
    }

    pub fn get_active_gamepad(&self) -> Option<gilrs::Gamepad<'_>> {
        let manager = self.gamepad_manager.as_ref()?;
        self.active_gamepad_id.map(|id| manager.gamepad(id))
    }

    pub fn gamepad_button_down(&self, button: Button) -> bool {
        if self
            .active_gamepad_id
            .is_some_and(|id| self.binding_gamepad_buttons_down.contains(&(id, button)))
        {
            return false;
        }
        if let Some(gamepad) = self.get_active_gamepad() {
            return gamepad
                .button_data(button)
                .map(|button| button.is_pressed())
                .unwrap_or(false);
        }

        false
    }

    /// When a gamepad button was last pressed or a stick pushed past half
    /// way, which rules out a resting stick's drift. Pomme-only: vanilla has
    /// no gamepad to count as input for its AFK frame limit.
    pub fn gamepad_used_at(&self) -> std::time::Instant {
        self.gamepad_used_at
    }

    pub fn on_gamepad_event(&mut self, event: &gilrs::Event) {
        self.active_gamepad_id = Some(event.id);
        if match event.event {
            gilrs::EventType::ButtonPressed(..) => true,
            gilrs::EventType::AxisChanged(_, value, _) => value.abs() > 0.5,
            _ => false,
        } {
            self.gamepad_used_at = std::time::Instant::now();
        }

        if let gilrs::EventType::ButtonReleased(button, _) = event.event {
            self.binding_gamepad_buttons_down
                .remove(&(event.id, button));
        } else if self.binding_capture {
            // DualSense triggers can emit an unmapped digital
            // ButtonPressed(Unknown) before the mapped analog trigger crosses
            // gilrs's press threshold and emits ButtonPressed(RightTrigger2).
            // Capture accepts the first press, so ignore Unknown rather than
            // letting the duplicate signal win. Unknown also cannot distinguish
            // different unmapped physical buttons.
            if let gilrs::EventType::ButtonPressed(button, _) = event.event
                && button != Button::Unknown
                && self.binding_gamepad_buttons_down.insert((event.id, button))
            {
                let input = InputKey::Controller(button);
                if input.metadata().is_some() {
                    self.binding_presses.push(input);
                }
            }
            return;
        }

        if let gilrs::EventType::ButtonPressed(button, _) = event.event {
            self.gamepad_buttons_just_pressed.insert((event.id, button));
        }

        let (button, pressed) = match event.event {
            gilrs::EventType::ButtonPressed(button, _) => (button, true),
            gilrs::EventType::ButtonReleased(button, _) => (button, false),
            _ => return,
        };
        self.press_gamepad_button(button, pressed);
    }

    fn press_gamepad_button(&mut self, button: Button, pressed: bool) {
        let actions = self.bound_actions(InputKey::Controller(button));
        if pressed {
            self.press_toggle_keys(&actions);
            self.press_dynamic_actions(&InputKey::Controller(button));
        }
        for action in actions {
            match action {
                // TODO: gamepad spectator-menu support (vanilla has none).
                Action::NextHotbarSlot
                    if pressed && !self.spectator && !self.menu_capture && !self.slot_locked =>
                {
                    self.selected_slot = (self.selected_slot + 1) % 9;
                }
                Action::PreviousHotbarSlot
                    if pressed && !self.spectator && !self.menu_capture && !self.slot_locked =>
                {
                    self.selected_slot = (self.selected_slot + 8) % 9;
                }
                Action::Destroy | Action::Use | Action::PickBlock if pressed => self.click(action),
                Action::ToggleInventory
                | Action::OpenMenu
                | Action::ChangePerspective
                | Action::OpenChat
                | Action::Close => {
                    self.recent_actions.insert(action, pressed);
                }
                Action::SpectatorHotbar if pressed => self.click_spectator_hotbar(),
                _ => {}
            }
        }
    }

    /// Every action bound to `input`: vanilla `KeyMapping.click` and `set`
    /// reach all the mappings on a key, not just the first.
    fn bound_actions(&self, input: InputKey) -> Vec<Action> {
        self.key_bindings
            .actions_for_input(&input)
            .copied()
            .collect()
    }

    /// Every live mod action bound to `input`.
    fn bound_dynamic_actions(&self, input: &InputKey) -> Vec<ModActionId> {
        self.key_bindings
            .dynamic_actions_for_input(input)
            .cloned()
            .collect()
    }

    /// Queues one press of `action`, vanilla `KeyMapping.click`.
    fn click(&mut self, action: Action) {
        *self.click_counts.entry(action).or_insert(0) += 1;
    }

    fn click_dynamic(&mut self, id: &ModActionId) {
        *self.dynamic_click_counts.entry(id.clone()).or_insert(0) += 1;
    }

    /// A press of `input` reaching every mod action bound to it, with no
    /// screen or text field taking the input.
    fn press_dynamic_actions(&mut self, input: &InputKey) {
        if !self.gameplay() {
            return;
        }
        for id in self.bound_dynamic_actions(input) {
            self.dynamic_just_pressed.insert(id.clone());
            self.click_dynamic(&id);
        }
    }

    /// Whether any input bound to the mod action is held, or a touch tap has it
    /// down.
    pub fn dynamic_action_held(&self, id: &ModActionId) -> bool {
        self.dynamic_touch_down.contains(id)
            || self
                .key_bindings
                .dynamic_inputs(id)
                .is_some_and(|mut inputs| inputs.any(|input| self.input_pressed(input)))
    }

    /// Whether the mod action was pressed since `clear_just_pressed_actions`.
    pub fn dynamic_action_just_pressed(&self, id: &ModActionId) -> bool {
        self.dynamic_just_pressed.contains(id)
    }

    /// Every queued press of the mod action, like `take_clicks`.
    pub fn dynamic_take_clicks(&mut self, id: &ModActionId) -> u32 {
        self.dynamic_click_counts.remove(id).unwrap_or(0)
    }

    /// A touch tap of a live mod action, held down until the next
    /// `clear_just_pressed_actions` like `TouchOutput::Tap`.
    pub fn tap_dynamic_action(&mut self, id: &ModActionId) {
        if !self.key_bindings.registry().contains(id) {
            return;
        }
        self.dynamic_touch_down.insert(id.clone());
        self.dynamic_just_pressed.insert(id.clone());
        self.click_dynamic(id);
        self.dynamic_tap_releases.push(id.clone());
    }

    /// Unloads one mod action and forgets everything it had pressed or queued.
    pub fn unregister_dynamic_action(&mut self, handle: &DynamicActionHandle) -> bool {
        if !self.key_bindings.unregister(handle) {
            return false;
        }
        self.forget_dynamic_actions(|id| id == handle.id());
        true
    }

    /// Unloads every mod action of `namespace`, as a mod unload does.
    pub fn unregister_dynamic_namespace(&mut self, namespace: &str) -> usize {
        let removed = self.key_bindings.unregister_namespace(namespace);
        self.forget_dynamic_actions(|id| id.namespace() == namespace);
        removed
    }

    fn forget_dynamic_actions(&mut self, gone: impl Fn(&ModActionId) -> bool) {
        self.dynamic_just_pressed.retain(|id| !gone(id));
        self.dynamic_touch_down.retain(|id| !gone(id));
        self.dynamic_tap_releases.retain(|id| !gone(id));
        self.dynamic_click_counts.retain(|id, _| !gone(id));
    }

    fn click_spectator_hotbar(&mut self) {
        if self.spectator && !self.menu_capture {
            self.click(Action::SpectatorHotbar);
        }
    }

    /// Whether any input bound to `action` is held.
    pub fn action_held(&self, action: Action) -> bool {
        if let Some(held) = self.held_override(action) {
            return held;
        }
        self.key_bindings
            .inputs_for_action(action)
            .any(|input| self.input_pressed(input))
    }

    /// Makes the tick's reads answer with what a mod left of the keys.
    fn hold(&mut self, held: HeldOverride) {
        self.held = Some(held);
        self.slot_locked = held.lock_hotbar;
    }

    /// Back to the live keys, once the tick has read them.
    pub fn release_hold(&mut self) {
        self.held = None;
    }

    pub fn unlock_slot(&mut self) {
        self.slot_locked = false;
    }

    fn held_override(&self, action: Action) -> Option<bool> {
        let held = self.held?;
        let consumed = held.consumed;
        let taken = match action {
            Action::Destroy => consumed.attack(),
            Action::Use => consumed.use_item(),
            Action::DropItem => consumed.drop(),
            Action::SwapOffhand => consumed.swap_hands(),
            _ => false,
        };
        if taken {
            return Some(false);
        }
        let movement = held.movement?;
        match action {
            Action::Forward => Some(movement.forward),
            Action::Backward => Some(movement.backward),
            Action::StrafeLeft => Some(movement.left),
            Action::StrafeRight => Some(movement.right),
            Action::Jump => Some(movement.jump),
            Action::Sneak => Some(movement.shift),
            Action::Sprint => Some(movement.sprint),
            _ => None,
        }
    }

    /// Presses of `action` queued for the next tick, without taking them.
    pub fn pending_clicks(&self, action: Action) -> u32 {
        self.click_counts.get(&action).copied().unwrap_or(0)
    }

    /// Whether any input bound to `action` was pressed since `end_frame`.
    pub fn action_input_just_pressed(&self, action: Action) -> bool {
        self.key_bindings
            .inputs_for_action(action)
            .any(|input| self.input_just_pressed(input))
    }

    pub fn performing_action(&self, action: Action) -> bool {
        if let Some(held) = self.held_override(action) {
            return held;
        }
        if self.touch_actions_down.contains(&action) {
            return true;
        }
        match action {
            Action::Jump => self.action_held(action) || self.touch.jump_held(),
            Action::ToggleInventory => {
                self.action_just_pressed(action) || self.bound_gamepad_button_down(action)
            }
            // Controller-only; keyboard Escape closes via OpenMenu and the chat
            // path.
            Action::Close => self.bound_gamepad_button_down(action),
            _ if self.controls.toggles(action) => self.toggle_keys.is_down(action),
            // DropItem and SwapOffhand are click-count driven
            // (`consume_click`); this is their held state only.
            Action::Sneak
            | Action::Sprint
            | Action::Destroy
            | Action::Use
            | Action::OpenMenu
            | Action::ViewPlayerList
            | Action::ChangePerspective
            | Action::OpenChat
            | Action::OpenCommands
            | Action::DropItem
            | Action::SwapOffhand
            | Action::SpectatorHotbar
            | Action::SpectatorOutlines => self.action_held(action),
            // Other actions do not have a held-state query here.
            _ => false,
        }
    }

    fn bound_gamepad_button_down(&self, action: Action) -> bool {
        self.key_bindings
            .inputs_for_action(action)
            .any(|input| match input {
                InputKey::Controller(button) => self.gamepad_button_down(*button),
                _ => false,
            })
    }

    /// Whether the physical key or button is currently held.
    pub fn input_pressed(&self, input: &InputKey) -> bool {
        match input {
            InputKey::Keyboard(key) => self.key_pressed(*key),
            InputKey::Mouse(button) => self.mouse_keys_down.contains(button),
            InputKey::Controller(button) => self.gamepad_button_down(*button),
        }
    }

    /// Physical presses since `end_frame`, including keyboard repeats.
    pub fn input_just_pressed(&self, input: &InputKey) -> bool {
        match input {
            InputKey::Keyboard(key) => self.key_just_pressed(*key),
            InputKey::Mouse(button) => self.mouse_buttons_just_pressed.contains(button),
            InputKey::Controller(button) => self
                .active_gamepad_id
                .is_some_and(|id| self.gamepad_buttons_just_pressed.contains(&(id, *button))),
        }
    }

    pub fn action_just_pressed(&self, action: Action) -> bool {
        self.recent_actions.get(&action).copied().unwrap_or(false)
    }

    /// Drops a pending action so a handler that already consumed the
    /// originating key press doesn't trigger it again.
    pub fn clear_action(&mut self, action: Action) {
        self.recent_actions.remove(&action);
    }

    pub fn clear_just_pressed_actions(&mut self) {
        self.recent_actions.clear();
        self.dynamic_just_pressed.clear();

        self.left_click.just_pressed = false;
        self.left_click.just_released = false;
        self.right_click.just_pressed = false;
        self.right_click.just_released = false;
        self.cursor_moved = false;

        // A release in the same pass as its press would overwrite it.
        for release in std::mem::take(&mut self.tap_releases) {
            self.touch_actions_down.remove(&release);
        }
        for release in std::mem::take(&mut self.dynamic_tap_releases) {
            self.dynamic_touch_down.remove(&release);
        }
    }

    fn gamepad_stick(&self, x_axis: gilrs::Axis, y_axis: gilrs::Axis) -> Option<glam::Vec2> {
        let gamepad = self.get_active_gamepad()?;
        let value = |axis| {
            gamepad
                .axis_data(axis)
                .map(|data| data.value())
                .unwrap_or(0f32)
        };
        let desired = glam::vec2(value(x_axis), value(y_axis)).clamp_length_max(1.0);

        (desired.length() >= 1E-1).then_some(desired)
    }

    pub fn get_gamepad_left_analog(&self) -> Option<glam::Vec2> {
        self.gamepad_stick(gilrs::Axis::LeftStickX, gilrs::Axis::LeftStickY)
    }

    /// The touch stick's or gamepad left stick's movement, touch first.
    pub fn analog_movement_axes(&self) -> Option<glam::Vec2> {
        if self.held.is_some_and(|held| held.movement.is_some()) {
            return None;
        }
        self.touch
            .stick()
            .or_else(|| self.get_gamepad_left_analog())
            .map(gamepad_movement_axes)
    }

    pub fn get_gamepad_right_analog(&self) -> Option<glam::Vec2> {
        self.gamepad_stick(gilrs::Axis::RightStickX, gilrs::Axis::RightStickY)
    }

    pub fn key_pressed(&self, key: KeyCode) -> bool {
        self.pressed.contains(&key)
    }

    #[cfg(test)]
    pub(crate) fn set_key_pressed_for_test(&mut self, key: KeyCode, pressed: bool) {
        if pressed {
            self.pressed.insert(key);
        } else {
            self.pressed.remove(&key);
        }
    }

    #[cfg(test)]
    pub(crate) fn set_cursor_captured_for_test(&mut self, captured: bool) {
        self.cursor_captured = captured;
    }

    /// Pressed since the last `end_frame`, OS key repeats included (vanilla
    /// screens and debug chords receive GLFW repeat events).
    /// The drop key this frame, for screens that throw items themselves
    /// (vanilla `AbstractContainerScreen.keyPressed`'s `keyDrop`).
    pub fn drop_key_just_pressed(&self) -> bool {
        self.action_input_just_pressed(Action::DropItem)
    }

    pub fn key_just_pressed(&self, key: KeyCode) -> bool {
        self.just_pressed.contains(&key)
    }

    /// Hotbar digit pressed since the last `end_frame`, for container swaps.
    pub fn hotbar_key_just_pressed(&self) -> Option<u8> {
        // `AbstractContainerScreen.checkHotbarKeyPressed` takes the first.
        (0..9).find(|&slot| self.action_input_just_pressed(HOTBAR_SLOTS[slot as usize]))
    }

    /// Consume one queued press of `action`, vanilla `KeyMapping.consumeClick`.
    pub fn consume_click(&mut self, action: Action) -> bool {
        match self.click_counts.get_mut(&action) {
            Some(count) if *count > 0 => {
                *count -= 1;
                true
            }
            _ => false,
        }
    }

    /// Vanilla `KeyboardHandler.keyPress` for a key a debug chord used: it is
    /// never clicked and `KeyMapping.set(key, false)` leaves it up, except
    /// the debug modifier and overlay keys, which stay down for the chord.
    pub fn consume_debug_key(&mut self, code: KeyCode) {
        if !self.key_bindings.matches_key(Action::DebugModifier, code)
            && !self.key_bindings.matches_key(Action::ToggleOverlay, code)
        {
            self.pressed.remove(&code);
        }
        for action in self.bound_actions(InputKey::Keyboard(code)) {
            if let Some(count) = self.click_counts.get_mut(&action) {
                *count = count.saturating_sub(1);
            }
        }
    }

    /// Every queued press of `action`, for a caller that loops over them.
    pub fn take_clicks(&mut self, action: Action) -> u32 {
        self.click_counts.remove(&action).unwrap_or(0)
    }

    pub fn clear_click_counts(&mut self) {
        self.click_counts.clear();
        self.dynamic_click_counts.clear();
        self.spectator_slot_presses.clear();
    }

    /// Vanilla `Gui.setScreen`'s `KeyMapping.releaseAll`: a press made
    /// before a screen opened was for the world and never reaches the
    /// screen. The game ticks consume presses, so one made since the last
    /// tick is still pending when a packet opens a screen. A mouse button
    /// held through the screen stays released after it, as `setAll` only
    /// puts the keyboard's keys back down.
    pub fn screen_opened(&mut self) {
        self.release_mouse_buttons();
        self.clear_click_counts();
        self.clear_just_pressed_actions();
    }

    /// Whether a screen is up, chat aside, running `screen_opened` when one
    /// comes up.
    pub fn set_menu_capture(&mut self, open: bool) {
        if open && !self.menu_capture {
            self.screen_opened();
        }
        self.menu_capture = open;
    }

    /// Tells the toggling keys whether a screen is up, chat and text fields
    /// included.
    pub fn set_screen_open(&mut self, open: bool) {
        self.toggle_keys
            .set_screen_open(open, &self.controls, &self.key_bindings);
    }

    /// `KeyMapping.resetToggleKeys`, which respawning runs.
    pub fn reset_toggle_keys(&mut self) {
        self.toggle_keys.reset();
    }

    /// `KeyMapping.set(key, true)` reaching the toggling mappings among
    /// `actions`, which vanilla runs only with no screen open.
    fn press_toggle_keys(&mut self, actions: &[Action]) {
        if !self.gameplay() {
            return;
        }
        for &action in actions {
            if self.controls.toggles(action) {
                self.toggle_keys.press(action);
            }
        }
    }

    /// Digit presses queued for the spectator menu since the last tick.
    pub fn take_spectator_slot_presses(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.spectator_slot_presses)
    }

    /// Frame-scoped input state; called once at the end of each redraw so a
    /// latch set outside its consumer's screen can't fire later.
    pub fn end_frame(&mut self) {
        self.just_pressed.clear();
        self.mouse_buttons_just_pressed.clear();
        self.mouse_just_released = false;
        self.gamepad_buttons_just_pressed.clear();
        #[cfg(feature = "test-harness")]
        {
            self.harness_ctrl = false;
            self.harness_released = None;
            if let Some(code) = self.harness_key_down.take() {
                self.just_pressed.insert(code);
            }
            let (pressed, released) = std::mem::take(&mut self.harness_mouse);
            self.mouse_buttons_just_pressed = pressed;
            self.mouse_just_released = released;
            if let Some((code, ctrl, _)) = self.harness_press {
                self.harness_ctrl = ctrl;
                self.on_key(code, ElementState::Pressed, false);
                self.on_key(code, ElementState::Released, false);
                self.harness_released = Some(code);
            }
        }
        self.up_pressed = false;
        self.down_pressed = false;
        self.page_up_pressed = false;
        self.page_down_pressed = false;
        self.text_events.clear();
        #[cfg(feature = "test-harness")]
        {
            if let Some((code, _, true)) = self.harness_press.take() {
                self.on_menu_key_press(Some(code), None);
            }
            if let Some(text) = self.harness_text.take() {
                self.on_menu_key_press(None, Some(&text));
            }
        }
    }

    pub fn weak_rumble_for_instant(&self) -> Result<(), gilrs::ff::Error> {
        self.weak_rumble_effect
            .as_ref()
            .map_or(Ok(()), Effect::play)
    }

    pub fn strong_rumble_for_tick(&self) -> Result<(), gilrs::ff::Error> {
        self.strong_rumble_effect
            .as_ref()
            .map_or(Ok(()), Effect::play)
    }

    pub fn on_key_event(&mut self, event: &KeyEvent) {
        if let Some(code) = key_code(event) {
            self.on_key(code, event.state, event.repeat);
        }
    }

    /// Presses and releases `code` for the next frame, as a real key event
    /// arriving between frames would, with Ctrl held for that frame when
    /// `ctrl` is set; `to_screen` also hands it to the focused screen, as
    /// `App::window_event` does while a text field has focus. The harness
    /// runs after the frame's update, so pressing now would be cleared
    /// before anything read it.
    #[cfg(feature = "test-harness")]
    pub fn press_key(&mut self, code: KeyCode, ctrl: bool, to_screen: bool) {
        self.harness_press = Some((code, ctrl, to_screen));
    }

    /// Holds `code` down, or lets it go, as a real key event would.
    #[cfg(feature = "test-harness")]
    pub fn hold_key(&mut self, code: KeyCode, down: bool, repeat: bool) {
        let state = if down {
            ElementState::Pressed
        } else {
            ElementState::Released
        };
        self.on_key(code, state, repeat);
        if down {
            self.harness_key_down = Some(code);
        } else {
            self.harness_key_up = Some(code);
        }
    }

    /// Presses or releases `button` as a real mouse event would.
    #[cfg(feature = "test-harness")]
    pub fn harness_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        self.on_mouse_button(button, state);
        match state {
            // Only a press the binding capture didn't take.
            ElementState::Pressed if self.mouse_buttons_just_pressed.contains(&button) => {
                self.harness_mouse.0.insert(button);
            }
            ElementState::Pressed => {}
            ElementState::Released => self.harness_mouse.1 = true,
        }
    }

    /// The key a harness `key_up` let go, once.
    #[cfg(feature = "test-harness")]
    pub fn take_harness_key_up(&mut self) -> Option<KeyCode> {
        self.harness_key_up.take()
    }

    /// The key a harness `press` released, once.
    #[cfg(feature = "test-harness")]
    pub fn take_harness_release(&mut self) -> Option<KeyCode> {
        self.harness_released.take()
    }

    /// Types `text` into the focused field on the next frame, as the
    /// keyboard's text input would.
    #[cfg(feature = "test-harness")]
    pub fn type_text(&mut self, text: String) {
        self.harness_text = Some(text);
    }

    fn on_key(&mut self, code: KeyCode, state: ElementState, repeat: bool) {
        if self.captures_key(code) {
            self.capture_keyboard_input(code, state, repeat);
            return;
        }
        match state {
            ElementState::Pressed => {
                self.pressed.insert(code);
                self.just_pressed.insert(code);
                self.press_bound_actions(InputKey::Keyboard(code));
            }
            ElementState::Released => {
                self.pressed.remove(&code);
            }
        }
    }

    /// Lets go of every held key and mouse button, as SDL does under vanilla
    /// on losing focus; winit sends those releases only on Windows and X11.
    /// Returns the keys let go, for the game's own release handling.
    // TODO: held gamepad buttons stay down; SDL drops background gamepad
    // events by default, gilrs keeps delivering them.
    pub fn release_all(&mut self) -> Vec<KeyCode> {
        let keys: Vec<KeyCode> = self
            .pressed
            .union(&self.binding_keys_down)
            .copied()
            .collect();
        for &code in &keys {
            self.on_key(code, ElementState::Released, false);
        }
        self.release_mouse_buttons();
        keys
    }

    fn release_mouse_buttons(&mut self) {
        for button in std::mem::take(&mut self.mouse_buttons_down) {
            self.on_mouse_button(button, ElementState::Released);
        }
    }

    /// No screen or text field is taking the input.
    fn gameplay(&self) -> bool {
        !self.text_capture && !self.menu_capture
    }

    /// Vanilla `KeyMapping.click` on a press of `input`, and what
    /// `handleKeybinds` does with it.
    fn press_bound_actions(&mut self, input: InputKey) {
        let actions = self.bound_actions(input);
        let gameplay = self.gameplay();
        self.press_toggle_keys(&actions);
        self.press_dynamic_actions(&input);
        // Vanilla `handleKeybinds` visits slots in order: the last selects,
        // and in spectator each one reaches the menu.
        if gameplay {
            for slot in hotbar_slots(&actions) {
                self.select_hotbar(slot);
            }
        }
        for action in actions {
            match action {
                Action::ToggleInventory if !self.text_capture => {
                    self.recent_actions.insert(action, true);
                }
                Action::Destroy
                | Action::Use
                | Action::PickBlock
                | Action::DropItem
                | Action::SwapOffhand
                | Action::ToggleSpectatorShaderEffects
                    if gameplay =>
                {
                    self.click(action);
                }
                // Screen cancellation follows Escape's route, including
                // recipe-book interception, without opening pause in play.
                Action::OpenMenu => {
                    self.recent_actions.insert(Action::OpenMenu, true);
                }
                Action::Close if self.menu_capture => {
                    self.recent_actions.insert(Action::OpenMenu, true);
                }
                Action::ChangePerspective | Action::OpenChat | Action::OpenCommands => {
                    self.recent_actions.insert(action, true);
                }
                Action::SpectatorHotbar if !self.text_capture => {
                    self.click_spectator_hotbar();
                }
                _ => {}
            }
        }
    }

    pub fn binding_capture_active(&self) -> bool {
        self.binding_capture
    }

    /// Binding editing only: do not turn the press that opened the editor into
    /// a binding, or replay pending menu input after capture ends.
    pub fn set_binding_capture(&mut self, active: bool) {
        if self.binding_capture == active {
            return;
        }
        self.binding_capture = active;
        self.binding_presses.clear();
        if active {
            self.clear_just_pressed_actions();
            self.clear_click_counts();
            self.just_pressed.clear();
            self.mouse_buttons_just_pressed.clear();
            self.gamepad_buttons_just_pressed.clear();
            self.text_events.clear();
            self.enter_pressed = false;
            self.escape_pressed = false;
            self.tab_pressed = false;
            self.f5_pressed = false;
            self.up_pressed = false;
            self.down_pressed = false;
            self.page_up_pressed = false;
            self.page_down_pressed = false;
        }
    }

    pub fn captures_key_event(&self, event: &KeyEvent) -> bool {
        key_code(event).is_some_and(|code| self.captures_key(code)) || self.binding_capture
    }

    fn captures_key(&self, code: KeyCode) -> bool {
        self.binding_capture || self.binding_keys_down.contains(&code)
    }

    fn capture_keyboard_input(&mut self, code: KeyCode, state: ElementState, repeat: bool) {
        if state.is_pressed() {
            let new_press = self.binding_keys_down.insert(code);
            if self.binding_capture && new_press && !repeat {
                let input = InputKey::Keyboard(code);
                if input.metadata().is_some() {
                    self.binding_presses.push(input);
                }
            }
        } else {
            self.binding_keys_down.remove(&code);
            self.pressed.remove(&code);
        }
    }

    pub fn take_binding_presses(&mut self) -> Vec<InputKey> {
        std::mem::take(&mut self.binding_presses)
    }

    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    pub fn modifiers_state(&self) -> ModifiersState {
        self.modifiers.state()
    }

    pub fn on_menu_key_event(&mut self, event: &winit::event::KeyEvent) {
        if self.captures_key_event(event) || !event.state.is_pressed() {
            return;
        }

        self.on_menu_key_press(key_code(event), event.text.as_deref());
    }

    // Normalized press data keeps the screen route independent of winit's
    // platform-private KeyEvent fields.
    fn on_menu_key_press(&mut self, code: Option<KeyCode>, text: Option<&str>) {
        // The ordered event stream for caret-editing text fields. Chars are
        // suppressed while the edit modifier is held, like GLFW's char
        // callback for Ctrl (Cmd) chords.
        if let Some(code) = code {
            self.text_events
                .push(crate::ui::text_edit::TextInputEvent::Key {
                    code,
                    mods: self.key_mods(),
                });
        }
        let state = self.modifiers.state();
        if let Some(text) = text
            && !state.control_key()
            && !state.super_key()
        {
            for ch in text.chars() {
                if !ch.is_control() {
                    self.text_events
                        .push(crate::ui::text_edit::TextInputEvent::Char(ch));
                }
            }
        }

        if let Some(code) = code {
            match code {
                _ if self.key_bindings.matches_key(Action::Close, code) => {
                    self.escape_pressed = true
                }
                KeyCode::Enter | KeyCode::NumpadEnter => self.enter_pressed = true,
                KeyCode::Tab => self.tab_pressed = true,
                KeyCode::F5 => self.f5_pressed = true,
                // Chat history/scroll keys; latched here so OS key repeat
                // works like vanilla.
                KeyCode::ArrowUp => self.up_pressed = true,
                KeyCode::ArrowDown => self.down_pressed = true,
                KeyCode::PageUp => self.page_up_pressed = true,
                KeyCode::PageDown => self.page_down_pressed = true,
                _ => {}
            }
        }
    }

    pub fn drain_text_events(&mut self) -> Vec<crate::ui::text_edit::TextInputEvent> {
        std::mem::take(&mut self.text_events)
    }

    pub fn key_mods(&self) -> crate::ui::text_edit::KeyMods {
        let state = self.modifiers.state();
        crate::ui::text_edit::KeyMods {
            shift: self.shift_held(),
            ctrl: self.ctrl_held(),
            alt: state.alt_key(),
            super_key: state.super_key(),
        }
    }

    pub fn consume_menu_scroll(&mut self) -> f32 {
        self.consume_menu_scroll_xy().1
    }

    pub fn consume_menu_scroll_xy(&mut self) -> (f32, f32) {
        let scroll = (self.menu_scroll_x, self.menu_scroll);
        self.menu_scroll_x = 0.0;
        self.menu_scroll = 0.0;
        scroll
    }

    pub fn on_menu_scroll_xy(&mut self, x: f32, y: f32) {
        self.menu_scroll_x += x;
        self.menu_scroll += y;
    }

    pub fn enter_pressed(&mut self) -> bool {
        std::mem::take(&mut self.enter_pressed)
    }

    pub fn escape_pressed(&mut self) -> bool {
        std::mem::take(&mut self.escape_pressed)
    }

    pub fn tab_pressed(&mut self) -> bool {
        std::mem::take(&mut self.tab_pressed)
    }

    pub fn shift_held(&self) -> bool {
        #[cfg(feature = "test-harness")]
        if self.harness_shift {
            return true;
        }
        self.modifiers.state().shift_key()
    }

    #[cfg(feature = "test-harness")]
    pub fn hold_harness_shift(&mut self, held: bool) {
        self.harness_shift = held;
    }

    pub fn ctrl_held(&self) -> bool {
        #[cfg(feature = "test-harness")]
        if self.harness_ctrl {
            return true;
        }
        self.modifiers.state().control_key()
    }

    pub fn f5_pressed(&mut self) -> bool {
        std::mem::take(&mut self.f5_pressed)
    }

    pub fn up_pressed(&mut self) -> bool {
        std::mem::take(&mut self.up_pressed)
    }

    pub fn down_pressed(&mut self) -> bool {
        std::mem::take(&mut self.down_pressed)
    }

    pub fn page_up_pressed(&mut self) -> bool {
        std::mem::take(&mut self.page_up_pressed)
    }

    pub fn page_down_pressed(&mut self) -> bool {
        std::mem::take(&mut self.page_down_pressed)
    }

    pub fn selected_slot(&self) -> u8 {
        self.selected_slot
    }

    /// The server's held slot; the handler has already checked it is a hotbar
    /// index.
    pub fn set_selected_slot(&mut self, slot: u8) {
        self.selected_slot = slot;
    }

    pub fn on_scroll(&mut self, delta: f32) {
        if self.menu_capture || self.slot_locked {
            return;
        }
        if delta > 0.0 {
            self.selected_slot = (self.selected_slot + 8) % 9;
        } else if delta < 0.0 {
            self.selected_slot = (self.selected_slot + 1) % 9;
        }
    }

    /// `gameplay`: the world has the input (no screen, chat or pause menu).
    pub fn on_touch(&mut self, touch: &Touch, gameplay: bool, layout: &TouchLayout) {
        let p = glam::vec2(touch.location.x as f32, touch.location.y as f32);
        let out = self.touch.on_touch(
            touch.id,
            touch.phase,
            p,
            gameplay,
            layout,
            std::time::Instant::now(),
        );
        self.apply_touch(out);
    }

    /// Vanilla `handleKeybinds`: in spectator a hotbar slot drives the
    /// spectator menu and never touches the carried slot.
    fn select_hotbar(&mut self, slot: u8) {
        if self.spectator {
            self.spectator_slot_presses.push(slot);
        } else if !self.slot_locked {
            self.selected_slot = slot;
        }
    }

    pub fn touch(&self) -> &TouchControls {
        &self.touch
    }

    /// The mod actions that get a touch button, in the order of the Key Binds
    /// screen, as many as fit.
    pub fn touch_mod_actions(&self) -> Vec<&DynamicActionDef> {
        let mut actions: Vec<_> = self.key_bindings.registry().iter().collect();
        actions.sort_by(|a, b| {
            a.ui_order
                .cmp(&b.ui_order)
                .then_with(|| (a.id.namespace(), a.id.path()).cmp(&(b.id.namespace(), b.id.path())))
        });
        actions.truncate(MAX_MOD_BUTTONS);
        actions
    }

    pub fn touch_layout(&self, width: f32, height: f32, gs: f32) -> TouchLayout {
        TouchLayout {
            width,
            height,
            gs,
            mod_actions: self.touch_mod_actions().len(),
        }
    }

    /// Gameplay gestures target actions independently of physical bindings;
    /// screen touches remain pointer events.
    fn apply_touch(&mut self, out: Vec<TouchOutput>) {
        for output in out {
            match output {
                TouchOutput::Look(delta) => self.on_mouse_motion((delta.x.into(), delta.y.into())),
                TouchOutput::PointerDown => {
                    self.on_mouse_button(MouseButton::Left, ElementState::Pressed);
                }
                TouchOutput::PointerUp => {
                    self.on_mouse_button(MouseButton::Left, ElementState::Released);
                }
                TouchOutput::DestroyStart => {
                    self.touch_actions_down.insert(Action::Destroy);
                    self.click(Action::Destroy);
                }
                TouchOutput::DestroyEnd | TouchOutput::DestroyCancel => {
                    self.touch_actions_down.remove(&Action::Destroy);
                }
                TouchOutput::Use => {
                    self.touch_actions_down.insert(Action::Use);
                    self.click(Action::Use);
                    self.tap_releases.push(Action::Use);
                }
                TouchOutput::Tap(action) => {
                    self.touch_actions_down.insert(action);
                    self.recent_actions.insert(action, true);
                    self.tap_releases.push(action);
                }
                TouchOutput::ModAction(index) => {
                    let id = self
                        .touch_mod_actions()
                        .get(index)
                        .map(|def| def.id.clone());
                    if let Some(id) = id {
                        self.tap_dynamic_action(&id);
                    }
                }
                TouchOutput::Hotbar(slot) => self.select_hotbar(slot),
                TouchOutput::PointerMove(p) => self.on_cursor_moved(p.x, p.y),
            }
        }
    }

    pub fn on_mouse_motion(&mut self, delta: (f64, f64)) {
        self.mouse_delta.0 += delta.0;
        self.mouse_delta.1 += delta.1;
    }

    pub fn consume_mouse_delta(&mut self) -> (f64, f64) {
        let delta = self.mouse_delta;
        self.mouse_delta = (0.0, 0.0);
        delta
    }

    pub fn on_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        if self.binding_capture && state.is_pressed() {
            let input = InputKey::Mouse(button);
            if input.metadata().is_some() {
                self.binding_presses.push(input);
            }
            return;
        }
        let was_pressed = match state {
            ElementState::Pressed => true,
            ElementState::Released => false,
        };

        if was_pressed {
            self.mouse_buttons_down.insert(button);
            self.mouse_buttons_just_pressed.insert(button);
        } else {
            self.mouse_buttons_down.remove(&button);
            self.mouse_keys_down.remove(&button);
            self.mouse_just_released = true;
        }
        match button {
            MouseButton::Left => self.left_click.set(was_pressed),
            MouseButton::Right => self.right_click.set(was_pressed),
            _ => (),
        }

        // Vanilla `MouseHandler.onButton` sets and clicks a button's mappings
        // only with no screen open.
        if was_pressed && self.gameplay() {
            self.mouse_keys_down.insert(button);
            self.press_bound_actions(InputKey::Mouse(button));
        }
    }

    /// Whether any mouse button went down this frame.
    pub fn mouse_just_pressed(&self) -> bool {
        !self.mouse_buttons_just_pressed.is_empty()
    }

    /// Whether any mouse button went up this frame.
    pub fn mouse_just_released(&self) -> bool {
        self.mouse_just_released
    }

    pub fn left_just_pressed(&self) -> bool {
        self.left_click.just_pressed
    }

    pub fn right_just_pressed(&self) -> bool {
        self.right_click.just_pressed
    }

    pub fn left_held(&self) -> bool {
        self.left_click.held
    }

    pub fn right_held(&self) -> bool {
        self.right_click.held
    }

    pub fn on_cursor_moved(&mut self, x: f32, y: f32) {
        self.cursor_pos = (x, y);
        self.cursor_moved = true;
    }

    pub fn cursor_moved_this_frame(&self) -> bool {
        self.cursor_moved
    }

    pub fn cursor_pos(&self) -> (f32, f32) {
        self.cursor_pos
    }

    pub fn is_cursor_captured(&self) -> bool {
        self.cursor_captured
    }
}

/// A wheel step in GLFW's units, which vanilla reads: lines, with precise
/// (trackpad) deltas at a tenth of a pixel on macOS and Wayland.
pub fn scroll_amount(delta: MouseScrollDelta) -> (f32, f32) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => (x, y),
        MouseScrollDelta::PixelDelta(p) => (p.x as f32 / 10.0, p.y as f32 / 10.0),
    }
}

/// The key's code, with Android's Back as Escape: it arrives with no physical
/// code, and closes screens and chat as Escape does.
pub fn key_code(event: &KeyEvent) -> Option<KeyCode> {
    key_code_of(&event.physical_key, &event.logical_key)
}

fn key_code_of(physical: &PhysicalKey, logical: &Key) -> Option<KeyCode> {
    match (physical, logical) {
        (PhysicalKey::Code(code), _) => Some(*code),
        (_, Key::Named(NamedKey::BrowserBack)) => Some(KeyCode::Escape),
        _ => None,
    }
}

/// The hotbar actions, slot 0 first.
const HOTBAR_SLOTS: [Action; 9] = [
    Action::Hotbar1,
    Action::Hotbar2,
    Action::Hotbar3,
    Action::Hotbar4,
    Action::Hotbar5,
    Action::Hotbar6,
    Action::Hotbar7,
    Action::Hotbar8,
    Action::Hotbar9,
];

/// The hotbar slots among `actions`, in slot order.
fn hotbar_slots(actions: &[Action]) -> impl Iterator<Item = u8> + '_ {
    (0..9u8).filter(|&slot| actions.contains(&HOTBAR_SLOTS[slot as usize]))
}

/// Build a single-motor force-feedback effect targeting the FF-capable gamepads
/// connected right now. Rumble is best-effort: returns `None` if no controller
/// supports it or the effect can't be created.
///
/// TODO: the effect is bound to the gamepads present when this runs (startup);
/// a controller connected later won't rumble until this is rebuilt on hotplug.
fn build_rumble_effect(
    manager: &mut Gilrs,
    kind: gilrs::ff::BaseEffectType,
    duration: gilrs::ff::Ticks,
) -> Option<Effect> {
    let ff_supported = manager
        .gamepads()
        .filter_map(|(id, gp)| gp.is_ff_supported().then_some(id))
        .collect::<Vec<_>>();
    if ff_supported.is_empty() {
        return None;
    }

    EffectBuilder::new()
        .add_effect(BaseEffect {
            kind,
            scheduling: Replay {
                play_for: duration,
                ..Default::default()
            },
            envelope: Default::default(),
        })
        .repeat(Repeat::For(duration))
        .gamepads(&ff_supported)
        .finish(manager)
        .map_err(|e| tracing::warn!("Failed to create rumble effect: {e}"))
        .ok()
}

impl Default for InputState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod binding_capture_tests {
    use super::*;

    fn input_with(key: KeyCode) -> InputState {
        let mut input = InputState::released();
        input.set_key_pressed_for_test(key, true);
        input
    }

    #[test]
    fn a_frame_carries_the_movement_keys_and_the_sprint_key() {
        let input = input_with(KeyCode::KeyW);
        let frame = InputFrame::from_input(&input);
        assert!(frame.movement().forward);
        assert!(!frame.movement().backward);
        assert!(!frame.movement().sprint);

        let input = input_with(KeyCode::ControlLeft);
        assert_eq!(
            InputFrame::from_input(&input).movement().sprint,
            input.action_held(Action::Sprint)
        );
    }

    #[test]
    fn a_frame_round_trips_through_the_mod_form() {
        let mut frame = InputFrame::from_input(&input_with(KeyCode::KeyW));
        frame.set_look(LookDelta::new(3.0, -1.0));
        let mut swallowed = frame.to_mod();
        assert!(swallowed.forward);
        assert_eq!((swallowed.look_yaw, swallowed.look_pitch), (3.0, -1.0));
        swallowed.forward = false;
        swallowed.look_yaw = 0.0;
        frame.apply_mod(swallowed);
        assert!(!frame.movement().forward);
        assert_eq!(frame.take_look(), LookDelta::new(0.0, -1.0));
    }

    #[test]
    fn a_held_override_replaces_the_keys_every_reader_sees_until_released() {
        let mut input = input_with(KeyCode::KeyW);
        input.set_key_pressed_for_test(KeyCode::Space, true);
        assert!(input.action_held(Action::Forward) && input.performing_action(Action::Jump));
        input.hold(HeldOverride {
            movement: Some(PlayerInputState::default()),
            consumed: ConsumedActions(PlayerActions {
                attack: true,
                ..PlayerActions::default()
            }),
            lock_hotbar: false,
        });
        assert!(!input.action_held(Action::Forward));
        assert!(!input.performing_action(Action::Jump));
        assert!(!input.performing_action(Action::Destroy));
        assert!(input.analog_movement_axes().is_none());
        assert!(!InputFrame::from_input(&input).movement().forward);
        input.release_hold();
        assert!(input.action_held(Action::Forward) && input.performing_action(Action::Jump));
    }

    #[test]
    fn blocked_actions_keep_the_held_slot_until_unlocked() {
        let mut input = InputState::released();
        input.hold(HeldOverride {
            movement: None,
            consumed: ConsumedActions::default(),
            lock_hotbar: true,
        });
        input.on_scroll(-1.0);
        input.select_hotbar(4);
        assert_eq!(input.selected_slot(), 0);
        input.unlock_slot();
        input.on_scroll(-1.0);
        assert_eq!(input.selected_slot(), 1);
        input.select_hotbar(4);
        assert_eq!(input.selected_slot(), 4);
    }

    #[test]
    fn a_frame_starts_with_no_look() {
        let mut frame = InputFrame::from_input(&InputState::released());
        assert_eq!(frame.take_look(), LookDelta::default());
    }

    #[test]
    fn filling_the_movement_later_keeps_the_look() {
        let mut frame = InputFrame::from_input(&InputState::released());
        frame.set_look(LookDelta::new(3.0, -1.0));
        frame.set_movement(&input_with(KeyCode::KeyW));
        assert!(frame.movement().forward);
        assert_eq!(frame.take_look(), LookDelta::new(3.0, -1.0));
    }

    #[test]
    fn taking_the_look_keeps_the_movement() {
        let mut frame = InputFrame::from_input(&input_with(KeyCode::KeyW));
        frame.set_look(LookDelta::new(4.0, -2.0));
        assert_eq!(frame.take_look(), LookDelta::new(4.0, -2.0));
        assert_eq!(frame.take_look(), LookDelta::default());
        assert!(frame.movement().forward);
    }

    #[test]
    fn the_jump_a_frame_carries_can_be_forced_on() {
        let state = player_input_state(&InputState::released(), glam::Vec2::ZERO, false);
        assert!(state.with_jump(true).jump);
        assert!(serverbound_player_input(&state.with_jump(true)).jump);
        assert!(!state.with_jump(false).jump);
    }

    #[test]
    fn a_frames_movement_converts_to_the_player_input_packet_unchanged() {
        let input = input_with(KeyCode::KeyW);
        let frame = InputFrame::from_input(&input);
        let packet = serverbound_player_input(frame.movement());
        assert!(packet.forward);
        assert!(!packet.backward && !packet.left && !packet.right);
    }

    #[test]
    fn a_neutral_frame_sends_a_neutral_packet() {
        let frame = InputFrame::from_input(&InputState::released());
        let packet = serverbound_player_input(frame.movement());
        assert!(
            !packet.forward
                && !packet.backward
                && !packet.left
                && !packet.right
                && !packet.jump
                && !packet.shift
                && !packet.sprint
        );
    }

    #[test]
    fn fixed_catalog_escape_preserves_legacy_pause_routing() {
        assert!(
            Action::OpenMenu
                .fixed_inputs()
                .contains(&InputKey::Keyboard(KeyCode::Escape))
        );
        assert!(
            Action::OpenMenu
                .defaults()
                .iter()
                .all(|input| !matches!(input, InputKey::Keyboard(_)))
        );
        let mut input = InputState::released();
        input.set_key_pressed_for_test(KeyCode::Escape, true);
        assert!(input.performing_action(Action::OpenMenu));
        assert!(!input.performing_action(Action::Close));
        input.set_key_pressed_for_test(KeyCode::Escape, false);
        assert!(!input.performing_action(Action::OpenMenu));
    }

    #[test]
    fn a_use_tap_is_seen_before_it_releases() {
        let mut input = InputState::released();
        input.apply_touch(vec![TouchOutput::Use]);
        assert_eq!(input.take_clicks(Action::Use), 1);
        assert!(input.performing_action(Action::Use));

        input.clear_just_pressed_actions();
        assert!(!input.performing_action(Action::Use));
    }

    /// Any button's release is seen for the rest of the frame.
    #[test]
    fn a_mouse_release_lasts_the_frame() {
        let mut input = InputState::released();
        input.on_mouse_button(MouseButton::Middle, ElementState::Pressed);
        assert!(input.mouse_just_pressed() && !input.mouse_just_released());
        input.on_mouse_button(MouseButton::Middle, ElementState::Released);
        assert!(input.mouse_just_released());
        input.end_frame();
        assert!(!input.mouse_just_pressed() && !input.mouse_just_released());
    }

    /// A harness press and release, both sent after a frame's update, are
    /// both seen in the next frame and gone the one after.
    #[cfg(feature = "test-harness")]
    #[test]
    fn harness_mouse_edges_last_into_the_next_frame() {
        let mut input = InputState::released();
        input.harness_mouse_button(MouseButton::Middle, ElementState::Pressed);
        input.harness_mouse_button(MouseButton::Middle, ElementState::Released);
        input.end_frame();
        assert!(input.mouse_just_pressed() && input.mouse_just_released());
        input.end_frame();
        assert!(!input.mouse_just_pressed() && !input.mouse_just_released());
    }

    #[test]
    fn debug_chord_key_is_not_held_but_the_modifier_is() {
        let mut input = InputState::released();
        for code in [KeyCode::F3, KeyCode::KeyD] {
            input.on_key(code, ElementState::Pressed, false);
            input.consume_debug_key(code);
        }
        assert!(!input.action_held(Action::StrafeRight));
        assert_eq!(input.take_clicks(Action::StrafeRight), 0);
        assert!(input.action_held(Action::DebugModifier));
    }

    #[test]
    fn releases_every_held_key_and_button() {
        let mut input = InputState::released();
        input.on_key(KeyCode::KeyW, ElementState::Pressed, false);
        input.on_mouse_button(MouseButton::Left, ElementState::Pressed);
        input.set_binding_capture(true);
        input.capture_keyboard_input(KeyCode::F3, ElementState::Pressed, false);
        input.set_binding_capture(false);

        let released: HashSet<KeyCode> = input.release_all().into_iter().collect();
        assert_eq!(released, HashSet::from([KeyCode::KeyW, KeyCode::F3]));
        assert!(!input.key_pressed(KeyCode::KeyW));
        assert!(!input.action_held(Action::Forward));
        assert!(!input.left_click.held);
        assert!(input.mouse_buttons_down.is_empty());
        assert!(input.binding_keys_down.is_empty());
    }

    #[test]
    fn keyboard_capture_suppresses_repeats_until_release() {
        let mut input = InputState::released();
        input.set_binding_capture(true);
        input.capture_keyboard_input(KeyCode::F3, ElementState::Pressed, false);
        input.capture_keyboard_input(KeyCode::F3, ElementState::Pressed, true);
        let presses = input.take_binding_presses();
        assert_eq!(presses.len(), 1);
        assert!(matches!(presses[0], InputKey::Keyboard(KeyCode::F3)));
        assert!(!input.key_pressed(KeyCode::F3));
        assert!(!input.key_just_pressed(KeyCode::F3));

        input.set_binding_capture(false);
        assert!(input.binding_keys_down.contains(&KeyCode::F3));
        input.capture_keyboard_input(KeyCode::F3, ElementState::Pressed, true);
        assert!(input.take_binding_presses().is_empty());
        input.capture_keyboard_input(KeyCode::F3, ElementState::Released, false);
        assert!(!input.binding_keys_down.contains(&KeyCode::F3));
    }

    #[test]
    fn mouse_capture_has_no_normal_clicks_and_cancellation_discards_presses() {
        let mut input = InputState::released();
        input.set_binding_capture(true);
        for button in [
            MouseButton::Left,
            MouseButton::Middle,
            MouseButton::Other(7),
        ] {
            input.on_mouse_button(button, ElementState::Pressed);
        }
        let presses = input.take_binding_presses();
        assert_eq!(presses.len(), 3);
        assert!(matches!(presses[2], InputKey::Mouse(MouseButton::Other(7))));
        assert!(!input.left_just_pressed());
        assert!(!input.left_held());
        assert!(input.click_counts.is_empty());
        assert!(input.recent_actions.is_empty());

        input.on_mouse_button(MouseButton::Right, ElementState::Pressed);
        input.set_binding_capture(false);
        assert!(input.take_binding_presses().is_empty());
        input.on_mouse_button(MouseButton::Left, ElementState::Pressed);
        assert!(input.left_just_pressed());
    }
}

#[cfg(test)]
mod key_code_tests {
    use winit::keyboard::{Key, KeyCode, NamedKey, NativeKey, NativeKeyCode, PhysicalKey};

    use super::key_code_of;

    #[test]
    fn android_back_is_escape() {
        let unidentified = PhysicalKey::Unidentified(NativeKeyCode::Android(4));
        assert_eq!(
            key_code_of(
                &PhysicalKey::Code(KeyCode::KeyT),
                &Key::Character("t".into())
            ),
            Some(KeyCode::KeyT)
        );
        assert_eq!(
            key_code_of(&unidentified, &Key::Named(NamedKey::BrowserBack)),
            Some(KeyCode::Escape)
        );
        assert_eq!(
            key_code_of(&unidentified, &Key::Unidentified(NativeKey::Android(4))),
            None
        );
    }
}

#[cfg(test)]
mod binding_lookup_tests {
    use super::action::DynamicActionDef;
    use super::*;

    #[test]
    fn a_screen_that_opens_gets_no_earlier_click() {
        let mut input = InputState::new();
        input.on_mouse_button(MouseButton::Right, ElementState::Pressed);
        assert!(input.right_just_pressed());
        input.screen_opened();
        assert!(!input.right_just_pressed());
        assert!(!input.consume_click(Action::Use));
        // Let go until it is pressed again, however long it stays down.
        assert!(!input.right_held());
        assert!(!input.performing_action(Action::Use));
        input.on_mouse_button(MouseButton::Right, ElementState::Released);
        input.on_mouse_button(MouseButton::Right, ElementState::Pressed);
        assert!(input.performing_action(Action::Use));
    }

    #[test]
    fn configured_close_routes_captured_keys_like_escape() {
        // Captured Close uses Escape's OpenMenu action, not controller Close.
        for text_capture in [false, true] {
            for code in [KeyCode::Escape, KeyCode::KeyJ] {
                let mut input = InputState::released();
                input.menu_capture = true;
                input.text_capture = text_capture;
                input
                    .key_bindings
                    .set(Action::Close, vec![InputKey::Keyboard(KeyCode::KeyJ)]);
                input.on_key(code, ElementState::Pressed, false);
                input.on_key(code, ElementState::Released, false);
                assert!(input.action_just_pressed(Action::OpenMenu), "{code:?}");
                assert!(!input.action_just_pressed(Action::Close));
            }
        }

        // Cancel must not become a second pause binding during gameplay.
        let mut input = InputState::released();
        input
            .key_bindings
            .set(Action::Close, vec![InputKey::Keyboard(KeyCode::KeyJ)]);
        input.on_key(KeyCode::KeyJ, ElementState::Pressed, false);
        assert!(!input.action_just_pressed(Action::OpenMenu));
    }

    #[test]
    fn configured_enter_close_precedes_menu_activation() {
        use crate::ui::menu::MenuInput;

        for code in [KeyCode::Enter, KeyCode::NumpadEnter] {
            for bound in [false, true] {
                let mut input = InputState::released();
                if bound {
                    input
                        .key_bindings
                        .set(Action::Close, vec![InputKey::Keyboard(code)]);
                }
                input.on_key(code, ElementState::Pressed, false);
                input.on_menu_key_press(Some(code), Some("\r"));
                let menu_input = MenuInput {
                    enter: input.enter_pressed(),
                    escape: input.escape_pressed(),
                    events: input.drain_text_events(),
                    ..MenuInput::backdrop()
                };
                assert_eq!(menu_input.activate(), !bound, "{code:?}, bound={bound}");
                assert_eq!(menu_input.escape, bound);
                assert_eq!(menu_input.events.len(), 1, "retain the text-edit key event");

                // Escape remains fixed even after Close is rebound to Enter.
                input.on_menu_key_press(Some(KeyCode::Escape), None);
                assert!(input.escape_pressed());
                assert!(!input.enter_pressed());
            }
        }
    }

    #[test]
    fn rebound_hotbar_routes_selection_spectator_and_captured_presses() {
        let mut input = InputState::released();
        input
            .key_bindings
            .set(Action::Hotbar3, vec![InputKey::Keyboard(KeyCode::KeyJ)]);
        input.on_key(KeyCode::Digit3, ElementState::Pressed, false);
        assert_eq!(input.selected_slot(), 0);
        input.on_key(KeyCode::Digit3, ElementState::Released, false);
        input.on_key(KeyCode::KeyJ, ElementState::Pressed, false);
        assert_eq!(input.selected_slot(), 2);
        input.on_key(KeyCode::KeyJ, ElementState::Released, false);
        input.end_frame();

        input.set_selected_slot(0);
        input.spectator = true;
        input.on_key(KeyCode::KeyJ, ElementState::Pressed, false);
        assert_eq!(input.selected_slot(), 0);
        assert_eq!(input.take_spectator_slot_presses(), [2]);
        input.on_key(KeyCode::KeyJ, ElementState::Released, false);
        input.end_frame();

        input.menu_capture = true;
        assert_eq!(input.hotbar_key_just_pressed(), None);
        input.on_key(KeyCode::KeyJ, ElementState::Pressed, false);
        assert!(input.take_spectator_slot_presses().is_empty());
        assert_eq!(input.selected_slot(), 0);
        assert_eq!(input.hotbar_key_just_pressed(), Some(2));
    }

    #[test]
    fn touch_actions_survive_rebinding_without_leaking_pointer_input() {
        let mut input = InputState::released();
        input.key_bindings.set(Action::Destroy, Vec::new());
        input.key_bindings.set(Action::ToggleInventory, Vec::new());
        input.apply_touch(vec![TouchOutput::DestroyStart]);
        assert!(input.performing_action(Action::Destroy));
        assert_eq!(input.take_clicks(Action::Destroy), 1);
        assert!(!input.left_just_pressed());
        assert!(!input.left_held());
        input.clear_just_pressed_actions();
        assert!(input.performing_action(Action::Destroy));
        input.apply_touch(vec![TouchOutput::DestroyCancel]);
        assert!(!input.performing_action(Action::Destroy));
        assert!(!input.left_click.just_released);

        input.apply_touch(vec![TouchOutput::Tap(Action::ToggleInventory)]);
        assert!(input.performing_action(Action::ToggleInventory));
        assert!(input.action_just_pressed(Action::ToggleInventory));
        input.clear_just_pressed_actions();
        assert!(!input.performing_action(Action::ToggleInventory));
        assert!(!input.action_just_pressed(Action::ToggleInventory));
        input.apply_touch(vec![TouchOutput::PointerDown]);
        assert!(input.left_just_pressed());
        input.apply_touch(vec![TouchOutput::PointerUp]);
        assert!(input.left_click.just_released);
    }

    fn register_mod_action(
        input: &mut InputState,
        id: &str,
        defaults: Vec<InputKey>,
    ) -> DynamicActionHandle {
        input
            .key_bindings
            .register(DynamicActionDef::for_test(id, defaults))
            .unwrap()
    }

    #[test]
    fn a_mod_action_is_held_just_pressed_and_clicked_from_the_keyboard() {
        let mut input = InputState::released();
        let wave = register_mod_action(
            &mut input,
            "mymod:wave",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        let id = wave.id();
        assert!(!input.dynamic_action_held(id));

        input.on_key(KeyCode::KeyG, ElementState::Pressed, false);
        input.on_key(KeyCode::KeyG, ElementState::Pressed, true);
        assert!(input.dynamic_action_held(id));
        assert!(input.dynamic_action_just_pressed(id));
        assert_eq!(input.dynamic_take_clicks(id), 2);
        assert_eq!(input.dynamic_take_clicks(id), 0);

        input.clear_just_pressed_actions();
        assert!(!input.dynamic_action_just_pressed(id));
        assert!(input.dynamic_action_held(id));
        input.on_key(KeyCode::KeyG, ElementState::Released, false);
        assert!(!input.dynamic_action_held(id));
    }

    #[test]
    fn a_touch_button_taps_the_mod_action_in_its_place_in_the_list() {
        let mut input = InputState::released();
        let first = register_mod_action(&mut input, "mymod:aaa", vec![]);
        let second = register_mod_action(&mut input, "mymod:bbb", vec![]);
        assert_eq!(input.touch_mod_actions().len(), 2);
        input.apply_touch(vec![TouchOutput::ModAction(1)]);
        assert!(input.dynamic_action_just_pressed(second.id()));
        assert!(!input.dynamic_action_just_pressed(first.id()));
        input.apply_touch(vec![TouchOutput::ModAction(7)]);
    }

    #[test]
    fn a_mod_action_follows_its_rebinding_and_a_screen_blocks_its_presses() {
        let mut input = InputState::released();
        let wave = register_mod_action(
            &mut input,
            "mymod:wave",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        input
            .key_bindings
            .set_dynamic(wave.id(), vec![InputKey::Keyboard(KeyCode::KeyH)]);
        input.on_key(KeyCode::KeyG, ElementState::Pressed, false);
        assert!(!input.dynamic_action_just_pressed(wave.id()));
        input.on_key(KeyCode::KeyH, ElementState::Pressed, false);
        assert!(input.dynamic_action_just_pressed(wave.id()));
        input.set_menu_capture(true);
        assert!(!input.dynamic_action_just_pressed(wave.id()));
        assert_eq!(input.dynamic_take_clicks(wave.id()), 0);
        input.on_key(KeyCode::KeyH, ElementState::Pressed, false);
        assert!(!input.dynamic_action_just_pressed(wave.id()));
    }

    #[test]
    fn a_mod_action_is_clicked_by_a_gamepad_button_and_a_mouse_button() {
        let mut input = InputState::released();
        let wave = register_mod_action(
            &mut input,
            "mymod:wave",
            vec![InputKey::Controller(Button::South)],
        );
        input.press_gamepad_button(Button::South, true);
        assert!(input.dynamic_action_just_pressed(wave.id()));
        assert_eq!(input.dynamic_take_clicks(wave.id()), 1);
        input.press_gamepad_button(Button::South, false);
        assert_eq!(input.dynamic_take_clicks(wave.id()), 0);

        input
            .key_bindings
            .set_dynamic(wave.id(), vec![InputKey::Mouse(MouseButton::Middle)]);
        input.on_mouse_button(MouseButton::Middle, ElementState::Pressed);
        assert!(input.dynamic_action_held(wave.id()));
        assert_eq!(input.dynamic_take_clicks(wave.id()), 1);
        input.on_mouse_button(MouseButton::Middle, ElementState::Released);
        assert!(!input.dynamic_action_held(wave.id()));
    }

    #[test]
    fn a_mod_action_tap_stays_down_until_the_presses_are_read() {
        let mut input = InputState::released();
        let wave = register_mod_action(&mut input, "mymod:wave", Vec::new());
        input.tap_dynamic_action(wave.id());
        assert!(input.dynamic_action_held(wave.id()));
        assert!(input.dynamic_action_just_pressed(wave.id()));
        assert_eq!(input.dynamic_take_clicks(wave.id()), 1);
        input.clear_just_pressed_actions();
        assert!(!input.dynamic_action_held(wave.id()));
        assert!(!input.dynamic_action_just_pressed(wave.id()));

        let absent = ModActionId::parse("mymod:absent").unwrap();
        input.tap_dynamic_action(&absent);
        assert!(!input.dynamic_action_held(&absent));
        assert_eq!(input.dynamic_take_clicks(&absent), 0);
    }

    #[test]
    fn opening_a_screen_or_capture_drops_pending_mod_action_presses() {
        let mut input = InputState::released();
        let wave = register_mod_action(
            &mut input,
            "mymod:wave",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        input.on_key(KeyCode::KeyG, ElementState::Pressed, false);
        input.screen_opened();
        assert!(!input.dynamic_action_just_pressed(wave.id()));
        assert_eq!(input.dynamic_take_clicks(wave.id()), 0);

        input.set_menu_capture(false);
        input.on_key(KeyCode::KeyG, ElementState::Pressed, false);
        input.set_binding_capture(true);
        assert!(!input.dynamic_action_just_pressed(wave.id()));
        assert_eq!(input.dynamic_take_clicks(wave.id()), 0);
    }

    #[test]
    fn unloading_a_mod_action_clears_its_state_but_keeps_its_saved_bindings() {
        let mut input = InputState::released();
        let wave = register_mod_action(
            &mut input,
            "mymod:wave",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        let other = register_mod_action(
            &mut input,
            "othermod:wave",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        input
            .key_bindings
            .set_dynamic(wave.id(), vec![InputKey::Keyboard(KeyCode::KeyH)]);
        input.on_key(KeyCode::KeyH, ElementState::Pressed, false);
        input.on_key(KeyCode::KeyG, ElementState::Pressed, false);
        input.tap_dynamic_action(wave.id());
        assert!(input.dynamic_action_just_pressed(wave.id()));

        assert!(input.unregister_dynamic_action(&wave));
        assert!(!input.unregister_dynamic_action(&wave));
        assert!(!input.dynamic_action_just_pressed(wave.id()));
        assert!(!input.dynamic_action_held(wave.id()));
        assert_eq!(input.dynamic_take_clicks(wave.id()), 0);
        input.clear_just_pressed_actions();
        assert!(input.dynamic_action_held(other.id()));
        assert_eq!(input.dynamic_take_clicks(other.id()), 1);

        let reloaded = register_mod_action(
            &mut input,
            "mymod:wave",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        assert!(
            input
                .key_bindings
                .dynamic_matches(reloaded.id(), &InputKey::Keyboard(KeyCode::KeyH))
        );
        assert!(!input.dynamic_action_just_pressed(reloaded.id()));
    }

    #[test]
    fn unloading_a_namespace_clears_only_its_actions() {
        let mut input = InputState::released();
        let one = register_mod_action(
            &mut input,
            "mymod:one",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        let two = register_mod_action(
            &mut input,
            "mymod:two",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        let kept = register_mod_action(
            &mut input,
            "keep:one",
            vec![InputKey::Keyboard(KeyCode::KeyG)],
        );
        input.on_key(KeyCode::KeyG, ElementState::Pressed, false);

        assert_eq!(input.unregister_dynamic_namespace("mymod"), 2);
        for gone in [&one, &two] {
            assert!(!input.dynamic_action_just_pressed(gone.id()));
            assert_eq!(input.dynamic_take_clicks(gone.id()), 0);
        }
        assert!(input.dynamic_action_just_pressed(kept.id()));
        assert_eq!(input.dynamic_take_clicks(kept.id()), 1);
    }

    #[test]
    fn rebound_drop_routes_gameplay_clicks_and_captured_key_presses() {
        let mut input = InputState::released();
        input
            .key_bindings
            .set(Action::DropItem, vec![InputKey::Keyboard(KeyCode::KeyJ)]);
        input.on_key(KeyCode::KeyQ, ElementState::Pressed, false);
        assert!(!input.drop_key_just_pressed());
        assert!(!input.consume_click(Action::DropItem));
        input.on_key(KeyCode::KeyJ, ElementState::Pressed, false);
        assert!(input.drop_key_just_pressed());
        assert!(input.consume_click(Action::DropItem));
        input.end_frame();
        input.menu_capture = true;
        input.on_key(KeyCode::KeyJ, ElementState::Pressed, true);
        assert!(input.drop_key_just_pressed());
        assert!(!input.consume_click(Action::DropItem));
    }

    #[test]
    fn rebound_mouse_actions_separate_ui_clicks_and_action_lifetimes() {
        let mut input = InputState::released();
        let button = MouseButton::Other(7);
        let mouse = InputKey::Mouse(button);
        input.key_bindings.set(Action::Destroy, vec![mouse]);
        input.key_bindings.set(Action::PickBlock, vec![mouse]);
        input.on_mouse_button(MouseButton::Left, ElementState::Pressed);
        assert!(input.left_just_pressed());
        assert_eq!(input.take_clicks(Action::Destroy), 0);
        assert_eq!(input.take_clicks(Action::PickBlock), 0);
        input.on_mouse_button(MouseButton::Left, ElementState::Released);
        input.clear_just_pressed_actions();

        input.on_mouse_button(button, ElementState::Pressed);
        assert!(!input.left_just_pressed());
        input.on_mouse_button(button, ElementState::Released);
        assert!(!input.input_pressed(&mouse));
        assert!(input.input_just_pressed(&mouse));
        input.end_frame();
        assert!(!input.input_just_pressed(&mouse));
        input.clear_just_pressed_actions();
        assert_eq!(input.take_clicks(Action::Destroy), 1);
        assert_eq!(input.take_clicks(Action::PickBlock), 1);
    }

    /// Vanilla `KeyMapping.click`: each press queues one click for the next
    /// tick, however soon it is let go.
    #[test]
    fn every_press_before_a_tick_counts() {
        let mut input = InputState::released();
        for (button, action) in [
            (MouseButton::Left, Action::Destroy),
            (MouseButton::Right, Action::Use),
            (MouseButton::Middle, Action::PickBlock),
        ] {
            for _ in 0..2 {
                input.on_mouse_button(button, ElementState::Pressed);
                input.on_mouse_button(button, ElementState::Released);
            }
            assert_eq!(input.take_clicks(action), 2, "{action:?}");
            assert_eq!(input.take_clicks(action), 0, "{action:?}");
        }
    }

    #[test]
    fn a_key_bound_to_two_actions_fires_both() {
        let mut input = InputState::released();
        let f = InputKey::Keyboard(KeyCode::KeyF);
        input.key_bindings.set(Action::DropItem, vec![f]);
        input.key_bindings.set(Action::SwapOffhand, vec![f]);
        input.on_key(KeyCode::KeyF, ElementState::Pressed, false);
        assert!(input.consume_click(Action::DropItem));
        assert!(input.consume_click(Action::SwapOffhand));
    }

    #[test]
    fn a_key_bound_to_two_hotbar_slots_selects_the_later_one() {
        let mut input = InputState::released();
        let j = InputKey::Keyboard(KeyCode::KeyJ);
        input.key_bindings.set(Action::Hotbar3, vec![j]);
        input.key_bindings.set(Action::Hotbar5, vec![j]);
        input.on_key(KeyCode::KeyJ, ElementState::Pressed, false);
        assert_eq!(input.selected_slot(), 4);
        input.on_key(KeyCode::KeyJ, ElementState::Released, false);

        input.spectator = true;
        input.on_key(KeyCode::KeyJ, ElementState::Pressed, false);
        assert_eq!(input.take_spectator_slot_presses(), [2, 4]);
    }

    #[test]
    fn pick_block_and_spectator_hotbar_follow_a_keyboard_binding() {
        let mut input = InputState::released();
        let k = InputKey::Keyboard(KeyCode::KeyK);
        input.key_bindings.set(Action::PickBlock, vec![k]);
        input.on_key(KeyCode::KeyK, ElementState::Pressed, false);
        input.on_key(KeyCode::KeyK, ElementState::Released, false);
        assert_eq!(input.take_clicks(Action::PickBlock), 1);

        input.on_mouse_button(MouseButton::Middle, ElementState::Pressed);
        assert_eq!(
            input.take_clicks(Action::PickBlock),
            0,
            "middle no longer picks"
        );

        input.key_bindings.set(Action::SpectatorHotbar, vec![k]);
        input.spectator = true;
        input.on_key(KeyCode::KeyK, ElementState::Pressed, false);
        assert!(input.consume_click(Action::SpectatorHotbar));
    }

    #[test]
    fn a_side_button_clicks_its_bound_actions_outside_screens() {
        let mut input = InputState::released();
        let side = MouseButton::Back;
        let mouse = InputKey::Mouse(side);
        input.key_bindings.set(Action::Hotbar3, vec![mouse]);
        input.key_bindings.set(Action::DropItem, vec![mouse]);
        input.on_mouse_button(side, ElementState::Pressed);
        input.on_mouse_button(side, ElementState::Released);
        assert_eq!(input.selected_slot(), 2);
        assert!(input.consume_click(Action::DropItem));
        input.end_frame();

        // A container screen swaps with it instead.
        input.selected_slot = 0;
        input.menu_capture = true;
        input.on_mouse_button(side, ElementState::Pressed);
        assert_eq!(input.selected_slot(), 0);
        assert!(!input.consume_click(Action::DropItem));
        assert_eq!(input.hotbar_key_just_pressed(), Some(2));
    }

    fn toggling_sneak() -> InputState {
        let mut input = InputState::released();
        input.controls.toggle_crouch = true;
        input
    }

    fn tap(input: &mut InputState, code: KeyCode) {
        input.on_key(code, ElementState::Pressed, false);
        input.on_key(code, ElementState::Released, false);
    }

    #[test]
    fn a_toggling_key_flips_on_each_press_and_ignores_its_release() {
        let mut input = toggling_sneak();
        tap(&mut input, KeyCode::ShiftLeft);
        assert!(input.performing_action(Action::Sneak));
        tap(&mut input, KeyCode::ShiftLeft);
        assert!(!input.performing_action(Action::Sneak));

        // Sprint still holds: its own option is off.
        input.on_key(KeyCode::ControlLeft, ElementState::Pressed, false);
        assert!(input.performing_action(Action::Sprint));
        input.on_key(KeyCode::ControlLeft, ElementState::Released, false);
        assert!(!input.performing_action(Action::Sprint));
    }

    #[test]
    fn a_toggling_mouse_button_flips_attack() {
        let mut input = InputState::released();
        input.controls.toggle_attack = true;
        input.on_mouse_button(MouseButton::Left, ElementState::Pressed);
        input.on_mouse_button(MouseButton::Left, ElementState::Released);
        assert!(input.performing_action(Action::Destroy));
        input.on_mouse_button(MouseButton::Left, ElementState::Pressed);
        assert!(!input.performing_action(Action::Destroy));
    }

    #[test]
    fn a_screen_takes_a_toggled_key_and_gives_it_back() {
        let mut input = toggling_sneak();
        tap(&mut input, KeyCode::ShiftLeft);

        input.menu_capture = true;
        input.set_screen_open(true);
        assert!(!input.performing_action(Action::Sneak));
        // A press for the screen isn't the key's.
        tap(&mut input, KeyCode::ShiftLeft);

        input.menu_capture = false;
        input.set_screen_open(false);
        assert!(input.performing_action(Action::Sneak));
    }

    #[test]
    fn a_button_pressed_in_a_screen_is_not_held_after_it_closes() {
        let mut input = InputState::released();
        input.on_mouse_button(MouseButton::Left, ElementState::Pressed);
        input.set_menu_capture(true);
        assert!(!input.performing_action(Action::Destroy));

        input.on_mouse_button(MouseButton::Left, ElementState::Pressed);
        input.set_menu_capture(false);
        assert!(input.left_held());
        assert!(!input.performing_action(Action::Destroy));

        input.on_mouse_button(MouseButton::Left, ElementState::Released);
        input.on_mouse_button(MouseButton::Left, ElementState::Pressed);
        assert!(input.performing_action(Action::Destroy));
    }

    #[test]
    fn respawning_lets_go_of_a_toggled_key() {
        let mut input = toggling_sneak();
        tap(&mut input, KeyCode::ShiftLeft);
        input.reset_toggle_keys();
        assert!(!input.performing_action(Action::Sneak));
    }

    #[test]
    fn held_actions_follow_a_binding_on_another_device() {
        let mut input = InputState::released();
        let side = MouseButton::Back;
        input
            .key_bindings
            .set(Action::Jump, vec![InputKey::Mouse(side)]);
        input.on_mouse_button(side, ElementState::Pressed);
        assert!(input.performing_action(Action::Jump));
        input.on_mouse_button(side, ElementState::Released);
        assert!(!input.performing_action(Action::Jump));
    }
}
