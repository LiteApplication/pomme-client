//! The hooks whose mods may cancel what the client is about to do: raw
//! input, interactions, chat and sounds, and the client commands a `chat`
//! mod registers.

use wasmtime::Store;
use wasmtime::component::{ComponentNamedList, ComponentType, Instance, Lift, Lower, TypedFunc};

use super::{LoadedMod, ModHost, ModState, each_in_chain, interface_export, typed_export};
use crate::cancel::{ActionResult, Outcome};
use crate::events::{EventCall, ModEvent};
use crate::chat::{
    ChatOutcome, ChatVerdict, ClientCommand, CommandCall, CommandRun, ReceivedCall, ReceivedChat,
    SentCall, SentChat,
};
use crate::interaction::{InteractCall, Interaction};
use crate::manifest::{Hook, Manifest};
use crate::raw_input::{RawCall, RawEvent};
use crate::sound::{SoundCall, SoundEvent, SoundOutcome, SoundVerdict};
use crate::timing::CallKind;

type RawInputFunc = TypedFunc<(RawCall,), (ActionResult,)>;
type InteractFunc = TypedFunc<(InteractCall,), (ActionResult,)>;
type ReceivedFunc = TypedFunc<(ReceivedCall,), (ChatVerdict,)>;
type SendFunc = TypedFunc<(SentCall,), (ChatVerdict,)>;
type CommandFunc = TypedFunc<(CommandCall,), (Result<(), String>,)>;
type SoundFunc = TypedFunc<(SoundCall,), (SoundVerdict,)>;

#[derive(Clone, Copy)]
struct ChatFuncs {
    received: ReceivedFunc,
    send: SendFunc,
    command: CommandFunc,
}

/// The exports of the hooks a mod declares among these four.
#[derive(Clone, Copy, Default)]
pub(super) struct Decisions {
    raw_input: Option<RawInputFunc>,
    interact: Option<InteractFunc>,
    chat: Option<ChatFuncs>,
    sound: Option<SoundFunc>,
}

fn export<P, R>(
    instance: &Instance,
    store: &mut Store<ModState>,
    interface: &str,
    name: &str,
) -> wasmtime::Result<TypedFunc<P, R>>
where
    P: ComponentNamedList + Lower,
    R: ComponentNamedList + Lift,
{
    let iface = interface_export(instance, store, interface)
        .ok_or_else(|| wasmtime::format_err!("missing export {interface}"))?;
    typed_export(instance, store, &iface, name)
}

impl Decisions {
    pub(super) fn resolve(
        manifest: &Manifest,
        instance: &Instance,
        store: &mut Store<ModState>,
    ) -> wasmtime::Result<Self> {
        let declared = |hook| manifest.declares(hook);
        Ok(Self {
            raw_input: declared(Hook::RawInput)
                .then(|| export(instance, store, "raw-input", "on-raw-input"))
                .transpose()?,
            interact: declared(Hook::Interaction)
                .then(|| export(instance, store, "interaction", "on-interact"))
                .transpose()?,
            chat: declared(Hook::Chat)
                .then(|| {
                    Ok::<_, wasmtime::Error>(ChatFuncs {
                        received: export(instance, store, "chat", "on-received")?,
                        send: export(instance, store, "chat", "on-send")?,
                        command: export(instance, store, "chat", "run-command")?,
                    })
                })
                .transpose()?,
            sound: declared(Hook::Sound)
                .then(|| export(instance, store, "sound", "on-sound"))
                .transpose()?,
        })
    }
}

/// What one mod answered: the verdict, and the value it changed, which only
/// counts when the verdict is a pass.
pub(super) struct Reply<S> {
    result: ActionResult,
    modified: Option<S>,
}

impl<S> Reply<S> {
    fn pass() -> Self {
        ActionResult::Pass.into()
    }
}

/// The answers of a chain so far: the outcome, and the value the mods before
/// the cancelling one changed.
struct Decision<S> {
    outcome: Outcome,
    state: S,
}

impl<S> Decision<S> {
    fn new(state: S) -> Self {
        Self {
            outcome: Outcome::default(),
            state,
        }
    }

    /// The mod that cancelled, which the mods after it are told of.
    fn cancelled_by(&self) -> Option<&str> {
        self.outcome.cancelled_by.as_deref()
    }

    fn record(&mut self, mod_id: &str, reply: Reply<S>) {
        if self.outcome.consumed() {
            return;
        }
        if reply.result.cancels() {
            self.outcome = Outcome {
                cancelled_by: Some(mod_id.to_owned()),
                result: reply.result,
            };
        } else if let Some(modified) = reply.modified {
            self.state = modified;
        }
    }
}

impl<S> From<ActionResult> for Reply<S> {
    fn from(result: ActionResult) -> Self {
        Self {
            result,
            modified: None,
        }
    }
}

impl LoadedMod {
    fn invoke<C, R>(&mut self, hook: Hook, func: TypedFunc<(C,), (R,)>, argument: C) -> Option<R>
    where
        C: ComponentType + Lower,
        R: ComponentType + Lift,
    {
        self.call(CallKind::Hook(hook), |store| func.call(store, (argument,)))
            .map(|(returned,)| returned)
    }

    fn raw_input(&mut self, event: &RawEvent, cancelled_by: Option<&str>) -> ActionResult {
        let Some(func) = self.decisions.raw_input else {
            return ActionResult::Pass;
        };
        let call = RawCall {
            event: event.clone(),
            cancelled_by: cancelled_by.map(str::to_owned),
        };
        self.invoke(Hook::RawInput, func, call).unwrap_or_default()
    }

    fn interact(&mut self, interaction: &Interaction, cancelled_by: Option<&str>) -> ActionResult {
        let Some(func) = self.decisions.interact else {
            return ActionResult::Pass;
        };
        let call = InteractCall {
            interaction: interaction.clone(),
            cancelled_by: cancelled_by.map(str::to_owned),
        };
        self.invoke(Hook::Interaction, func, call)
            .unwrap_or_default()
    }

    fn chat_received(
        &mut self,
        message: ReceivedChat,
        cancelled_by: Option<&str>,
    ) -> Reply<String> {
        let Some(funcs) = self.decisions.chat else {
            return Reply::pass();
        };
        let call = ReceivedCall {
            message,
            cancelled_by: cancelled_by.map(str::to_owned),
        };
        self.invoke(Hook::Chat, funcs.received, call)
            .map_or_else(Reply::pass, chat_reply)
    }

    fn chat_send(&mut self, message: SentChat, cancelled_by: Option<&str>) -> Reply<String> {
        let Some(funcs) = self.decisions.chat else {
            return Reply::pass();
        };
        let call = SentCall {
            message,
            cancelled_by: cancelled_by.map(str::to_owned),
        };
        self.invoke(Hook::Chat, funcs.send, call)
            .map_or_else(Reply::pass, chat_reply)
    }

    fn sound(&mut self, current: &SoundEvent, cancelled_by: Option<&str>) -> Reply<SoundEvent> {
        let Some(func) = self.decisions.sound else {
            return Reply::pass();
        };
        let call = SoundCall {
            sound: current.clone(),
            cancelled_by: cancelled_by.map(str::to_owned),
        };
        self.invoke(Hook::Sound, func, call)
            .map_or_else(Reply::pass, |verdict| Reply {
                result: verdict.result,
                modified: Some(current.changed_to(verdict.sound)),
            })
    }

    fn has_command(&self, name: &str) -> bool {
        !self.is_disabled() && self.store.data().chat.has(name)
    }

    fn event(&mut self, event: &ModEvent, cancelled_by: Option<&str>) -> ActionResult {
        let Some(func) = self.events else {
            return ActionResult::Pass;
        };
        let call = EventCall {
            event: event.clone(),
            cancelled_by: cancelled_by.map(str::to_owned),
        };
        self.invoke(Hook::Events, func, call).unwrap_or_default()
    }

    fn run_command(&mut self, name: &str, args: &str) -> Result<(), String> {
        let Some(funcs) = self.decisions.chat else {
            return Err("the mod handles no commands".to_owned());
        };
        let call = CommandCall {
            name: name.to_owned(),
            args: args.to_owned(),
        };
        self.invoke(Hook::Chat, funcs.command, call)
            .unwrap_or_else(|| Err(self.disabled.clone().unwrap_or_default()))
    }
}

fn chat_reply(verdict: ChatVerdict) -> Reply<String> {
    Reply {
        result: verdict.result,
        modified: verdict.replacement(),
    }
}

impl ModHost {
    /// Asks the mods of `hook` in chain order until one cancels, passing on
    /// what each changed. The mods after the one that cancelled are asked
    /// once more, told who cancelled, and what they answer is dropped. A mod
    /// that fails counts as a pass.
    fn decide<S>(
        &mut self,
        hook: Hook,
        state: S,
        mut ask: impl FnMut(&mut LoadedMod, &S, Option<&str>) -> Reply<S>,
    ) -> (Outcome, S) {
        let mut decision = Decision::new(state);
        self.run_hook(hook, |loaded| {
            let reply = ask(loaded, &decision.state, decision.cancelled_by());
            decision.record(loaded.id(), reply);
        });
        (decision.outcome, decision.state)
    }

    /// Whether the `raw_input` mods consume `event`, so the game must not
    /// handle it.
    pub fn raw_input(&mut self, event: &RawEvent) -> Outcome {
        self.decide(Hook::RawInput, (), |loaded, (), cancelled_by| {
            loaded.raw_input(event, cancelled_by).into()
        })
        .0
    }

    /// Tells every enabled `events` mod in order, each on its own budget. For
    /// an event that can be cancelled (`ModEvent::cancelable`) the chain stops
    /// at the first mod that cancels, the later ones are told who did, and the
    /// client must not apply the event. Any other event is applied whatever
    /// the mods answer.
    pub fn event(&mut self, event: &ModEvent) -> Outcome {
        if !event.cancelable() {
            self.run_hook(Hook::Events, |loaded| {
                loaded.event(event, None);
            });
            return Outcome::default();
        }
        self.decide(Hook::Events, (), |loaded, (), cancelled_by| {
            loaded.event(event, cancelled_by).into()
        })
        .0
    }

    /// Whether the `interaction` mods cancel `interaction`.
    pub fn interact(&mut self, interaction: &Interaction) -> Outcome {
        self.decide(Hook::Interaction, (), |loaded, (), cancelled_by| {
            loaded.interact(interaction, cancelled_by).into()
        })
        .0
    }

    /// What the `chat` mods make of a received line: cancelled, or the text
    /// as the chain left it.
    pub fn chat_received(&mut self, message: &ReceivedChat) -> ChatOutcome {
        let (outcome, text) = self.decide(
            Hook::Chat,
            message.text.clone(),
            |loaded, text, cancelled_by| {
                let message = ReceivedChat {
                    text: text.clone(),
                    sender: message.sender.clone(),
                    kind: message.kind,
                };
                loaded.chat_received(message, cancelled_by)
            },
        );
        ChatOutcome { outcome, text }
    }

    /// What the `chat` mods make of a line the player sends: cancelled, or
    /// the text as the chain left it.
    pub fn chat_send(&mut self, message: &SentChat) -> ChatOutcome {
        let (outcome, text) = self.decide(
            Hook::Chat,
            message.text.clone(),
            |loaded, text, cancelled_by| {
                let message = SentChat {
                    text: text.clone(),
                    kind: message.kind,
                };
                loaded.chat_send(message, cancelled_by)
            },
        );
        ChatOutcome { outcome, text }
    }

    /// What the `sound` mods make of a sound: cancelled, or the sound as the
    /// chain left it.
    pub fn sound(&mut self, sound: &SoundEvent) -> SoundOutcome {
        let (outcome, sound) =
            self.decide(Hook::Sound, sound.clone(), |loaded, sound, cancelled_by| {
                loaded.sound(sound, cancelled_by)
            });
        SoundOutcome { outcome, sound }
    }

    /// Runs the client command `line` (without its slash) in the mod that
    /// registered its first word, or returns `None` when no running mod did.
    pub fn run_client_command(&mut self, line: &str) -> Option<CommandRun> {
        let line = line.trim();
        let (name, args) = line
            .split_once(char::is_whitespace)
            .map_or((line, ""), |(name, args)| (name, args.trim_start()));
        let index = self
            .lifecycle_chain
            .iter()
            .copied()
            .find(|&index| self.mods[index].has_command(name))?;
        let loaded = &mut self.mods[index];
        Some(CommandRun {
            mod_id: loaded.id().to_owned(),
            result: loaded.run_command(name, args),
        })
    }

    /// The client commands of the running mods, by name, for tab completion.
    #[must_use]
    pub fn client_commands(&self) -> Vec<ClientCommand> {
        let mut commands: Vec<ClientCommand> = self
            .mods
            .iter()
            .filter(|loaded| !loaded.is_disabled())
            .flat_map(|loaded| loaded.store.data().chat.commands())
            .collect();
        commands.sort_by(|a, b| a.name.cmp(&b.name));
        commands
    }

    /// The lines mods asked to show in the local chat since the last call, in
    /// the order of the mods and of their asks.
    pub fn take_feedback(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        each_in_chain(&mut self.mods, &self.lifecycle_chain, false, |loaded| {
            lines.extend(loaded.store.data_mut().chat.take_feedback());
        });
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(result: ActionResult, modified: Option<&str>) -> Reply<String> {
        Reply {
            result,
            modified: modified.map(str::to_owned),
        }
    }

    #[test]
    fn mods_that_pass_hand_their_changes_down_the_chain() {
        let mut decision = Decision::new("a".to_owned());
        decision.record("one", reply(ActionResult::Pass, Some("b")));
        decision.record("two", reply(ActionResult::Pass, None));
        decision.record("three", reply(ActionResult::Pass, Some("c")));
        assert_eq!(decision.state, "c");
        assert_eq!(decision.outcome, Outcome::default());
        assert_eq!(decision.cancelled_by(), None);
    }

    #[test]
    fn the_first_mod_that_cancels_wins_and_the_later_ones_cannot_change_anything() {
        let mut decision = Decision::new("a".to_owned());
        decision.record("one", reply(ActionResult::Pass, Some("b")));
        decision.record("two", reply(ActionResult::Consume, Some("ignored")));
        assert_eq!(decision.cancelled_by(), Some("two"));
        decision.record("three", reply(ActionResult::Fail, Some("ignored")));
        decision.record("four", reply(ActionResult::Pass, Some("ignored")));
        assert_eq!(decision.state, "b");
        assert_eq!(
            decision.outcome,
            Outcome {
                cancelled_by: Some("two".into()),
                result: ActionResult::Consume
            }
        );
    }

    #[test]
    fn what_a_cancelling_mod_changed_is_dropped() {
        let mut decision = Decision::new("a".to_owned());
        decision.record("one", reply(ActionResult::Success, Some("b")));
        assert_eq!(decision.state, "a");
    }
}
