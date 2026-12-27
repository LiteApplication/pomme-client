//! The component's exports. `#[mod_main]` implements [`Mod`] for the mod and
//! names it to the SDK, which implements the generated traits over it.

use crate::bindings::exports::pomme::mods::{
    block_handler, chat as chat_wire, events as events_wire, frames as frames_wire,
    hud as hud_wire, input, interaction as interaction_wire, lifecycle, payload_handler,
    raw_input as raw_input_wire, screens as screens_wire, sound as sound_wire,
    tooltip as tooltip_wire, view, worker_handler,
};
use crate::bindings::pomme::mods::{cancel, item};
use crate::blocks::{BlockQuery, CacheValue};
use crate::convert::Cross;
use crate::events::{
    self, ClientInputEvents, ClientLifecycleEvents, ClientPlayConnectionEvents, ClientTickEvents,
    ConfigEvents, WorldRenderEvents,
};
use crate::frames::FrameVerdict;
use crate::{
    InputFrame, RenderView, chat, hud, interaction, network, raw_input, screens, sound, tooltip,
};

/// What `#[mod_main]` knows about a mod.
pub trait Mod {
    fn id(&self) -> &'static str;
    /// The hooks the manifest declares.
    fn hooks(&self) -> &'static [&'static str];
    fn keybinds(&self) -> &'static [&'static str];
    /// The hooks a `#[hook]` or `#[frames]` function handles.
    fn handlers(&self) -> Vec<&'static str>;
    /// Fails for a block that declares a cache and has no handler.
    fn check_blocks(&self) -> Result<(), String>;
    fn register(&self) -> Result<(), String>;
    fn unload(&self);
    fn tick_start(&self);
    fn tick_end(&self);
    fn join(&self);
    fn disconnect(&self);
    fn resources_reloaded(&self);
    fn config_changed(&self);
    fn build_view(&self, view: &mut RenderView);
    fn filter_input(&self, frame: &mut InputFrame);
    fn frames_in(&self, frame: &[u8]) -> FrameVerdict;
    fn frames_out(&self, frame: &[u8]) -> FrameVerdict;
    fn config_frames_in(&self, frame: &[u8]) -> FrameVerdict;
    fn config_frames_out(&self, frame: &[u8]) -> FrameVerdict;
    /// None for a block without a handler.
    fn compute_cache(&self, query: &BlockQuery) -> Option<Vec<CacheValue>>;
    fn on_message(&self, from: &str, data: &[u8]);
}

#[cfg(target_arch = "wasm32")]
fn module() -> &'static dyn Mod {
    unsafe extern "Rust" {
        safe fn __pomme_exports() -> &'static dyn Mod;
    }
    __pomme_exports()
}

#[cfg(not(target_arch = "wasm32"))]
fn module() -> &'static dyn Mod {
    unreachable!("only the component is called by the host")
}

struct Exports;

#[cfg(target_arch = "wasm32")]
crate::bindings::export!(Exports with_types_in crate::bindings);

impl lifecycle::Guest for Exports {
    fn register() -> Result<(), String> {
        let module = module();
        module.check_blocks()?;
        events::begin(module.id(), module.hooks(), module.keybinds());
        for hook in module.handlers() {
            events::note_handler(hook);
        }
        let own = module.register();
        chat::register_commands();
        events::finish(own)
    }

    fn unload() {
        module().unload();
        ClientLifecycleEvents::client_stopping().invoke();
    }

    fn tick_start() {
        module().tick_start();
        ClientTickEvents::start_client_tick().invoke();
    }

    fn tick_end() {
        module().tick_end();
        ClientTickEvents::end_client_tick().invoke();
    }

    fn join() {
        module().join();
        ClientPlayConnectionEvents::join().invoke();
    }

    fn disconnect() {
        module().disconnect();
        ClientPlayConnectionEvents::disconnect().invoke();
    }

    fn resources_reloaded() {
        module().resources_reloaded();
        ClientLifecycleEvents::resources_reloaded().invoke();
    }

    fn config_changed() {
        module().config_changed();
        ConfigEvents::changed().invoke();
    }
}

impl events_wire::Guest for Exports {
    fn on_event(call: events_wire::EventCall) -> cancel::ActionResult {
        events::dispatch(call).cross()
    }
}

impl view::Guest for Exports {
    fn build_view(view: view::RenderView) -> view::RenderView {
        let mut view: RenderView = view.cross();
        module().build_view(&mut view);
        WorldRenderEvents::build_view().invoke(&mut view);
        view.cross()
    }
}

impl input::Guest for Exports {
    fn filter_input(frame: input::InputFrame) -> input::InputFrame {
        let mut frame: InputFrame = frame.cross();
        module().filter_input(&mut frame);
        ClientInputEvents::filter_input().invoke(&mut frame);
        frame.cross()
    }
}

impl hud_wire::Guest for Exports {
    fn draw_hud(frame: hud_wire::Frame) -> hud_wire::Drawn {
        hud::draw(&frame)
    }
}

impl tooltip_wire::Guest for Exports {
    fn item_tooltip(stack: item::ItemStack, advanced: bool) -> Vec<tooltip_wire::Line> {
        tooltip::lines(&stack.cross(), advanced)
    }
}

impl screens_wire::Guest for Exports {
    fn draw_screen(frame: screens_wire::ScreenFrame) -> screens_wire::ScreenUi {
        screens::draw(&frame.cross())
    }

    fn clicked(screen: String, button: String) {
        screens::clicked(&screen, &button);
    }
}

impl raw_input_wire::Guest for Exports {
    fn on_raw_input(call: raw_input_wire::RawCall) -> cancel::ActionResult {
        raw_input::dispatch(call.event.cross(), call.cancelled_by).cross()
    }
}

impl interaction_wire::Guest for Exports {
    fn on_interact(call: interaction_wire::InteractCall) -> cancel::ActionResult {
        interaction::dispatch(call).cross()
    }
}

impl chat_wire::Guest for Exports {
    fn on_received(call: chat_wire::ReceivedCall) -> chat_wire::Verdict {
        let (result, text) = chat::dispatch_received(call.message.cross(), call.cancelled_by);
        chat_wire::Verdict {
            result: result.cross(),
            text,
        }
    }

    fn on_send(call: chat_wire::SentCall) -> chat_wire::Verdict {
        let (result, text) = chat::dispatch_send(call.message.cross(), call.cancelled_by);
        chat_wire::Verdict {
            result: result.cross(),
            text,
        }
    }

    fn run_command(call: chat_wire::CommandCall) -> Result<(), String> {
        chat::run_command(call.name, call.args)
    }
}

impl sound_wire::Guest for Exports {
    fn on_sound(call: sound_wire::SoundCall) -> sound_wire::SoundVerdict {
        let (result, sound) = sound::dispatch(call.sound.cross(), call.cancelled_by);
        sound_wire::SoundVerdict {
            result: result.cross(),
            sound: sound.cross(),
        }
    }
}

impl frames_wire::Guest for Exports {
    fn on_frame_in(frame: Vec<u8>) -> frames_wire::FrameVerdict {
        module().frames_in(&frame).cross()
    }

    fn on_frame_out(frame: Vec<u8>) -> frames_wire::FrameVerdict {
        module().frames_out(&frame).cross()
    }

    fn on_config_frame_in(frame: Vec<u8>) -> frames_wire::FrameVerdict {
        module().config_frames_in(&frame).cross()
    }

    fn on_config_frame_out(frame: Vec<u8>) -> frames_wire::FrameVerdict {
        module().config_frames_out(&frame).cross()
    }
}

impl payload_handler::Guest for Exports {
    fn on_payload(channel: String, data: Vec<u8>) {
        network::dispatch(&channel, &data);
    }
}

impl block_handler::Guest for Exports {
    fn compute_cache(
        query: block_handler::CacheQuery,
    ) -> Result<Vec<block_handler::CacheValue>, String> {
        let query = BlockQuery::new(query);
        module()
            .compute_cache(&query)
            .cross()
            .ok_or_else(|| format!("{} has no cache handler", query.block()))
    }
}

impl worker_handler::Guest for Exports {
    fn on_message(from: String, data: Vec<u8>) {
        module().on_message(&from, &data);
    }
}
