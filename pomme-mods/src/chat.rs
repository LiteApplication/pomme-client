//! Chat and client commands: what a `chat` mod is told of the messages the
//! player sends and receives, and the `chat-control` import with which it
//! registers commands and shows lines in the local chat.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use wasmtime::StoreContextMut;
use wasmtime::component::{ComponentType, Lift, Linker, Lower};

use crate::cancel::{ActionResult, Outcome};
use crate::draw::truncate_at_boundary;
use crate::host::{ModState, interface};

pub const MAX_COMMANDS_PER_MOD: usize = 32;
pub const MAX_COMMAND_NAME_BYTES: usize = 32;
/// What a mod's replacement of a message may grow to.
pub(crate) const MAX_CHAT_BYTES: usize = 1 << 16;
const MAX_USAGE_BYTES: usize = 256;
const MAX_FEEDBACK_BYTES: usize = 1024;
pub const MAX_FEEDBACK_PER_CALL: u32 = 16;
const MAX_QUEUED_FEEDBACK: usize = 64;

static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);

/// Whether a line came from the server as a system message or from a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(enum)]
#[repr(u8)]
pub enum ChatKind {
    #[component(name = "game")]
    Game,
    #[component(name = "chat")]
    Chat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ComponentType, Lift, Lower)]
#[component(enum)]
#[repr(u8)]
pub enum SendKind {
    #[component(name = "message")]
    Message,
    #[component(name = "command")]
    Command,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct ReceivedChat {
    pub text: String,
    pub sender: Option<String>,
    pub kind: ChatKind,
}

/// A line the player sent; a command is without its slash.
#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub struct SentChat {
    pub text: String,
    pub kind: SendKind,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct ChatVerdict {
    #[component(name = "result")]
    pub result: ActionResult,
    pub text: Option<String>,
}

impl ChatVerdict {
    /// The replacement text, kept to the cap.
    pub(crate) fn replacement(self) -> Option<String> {
        self.text.map(|mut text| {
            truncate_at_boundary(&mut text, MAX_CHAT_BYTES);
            text
        })
    }
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct ReceivedCall {
    pub message: ReceivedChat,
    #[component(name = "cancelled-by")]
    pub cancelled_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct SentCall {
    pub message: SentChat,
    #[component(name = "cancelled-by")]
    pub cancelled_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, ComponentType, Lift, Lower)]
#[component(record)]
pub(crate) struct CommandCall {
    pub name: String,
    pub args: String,
}

/// How the mods decided on a chat line, and the text it ends up with after
/// the mods that modified it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatOutcome {
    pub outcome: Outcome,
    pub text: String,
}

/// A client command a mod registered, for tab completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientCommand {
    pub name: String,
    pub usage: String,
    pub mod_id: String,
}

/// What running a client command came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRun {
    pub mod_id: String,
    pub result: Result<(), String>,
}

#[derive(ComponentType, Lift, Lower, Debug, Clone, Copy, PartialEq, Eq)]
#[component(enum)]
#[repr(u8)]
pub(crate) enum CommandError {
    #[component(name = "invalid-name")]
    InvalidName,
    #[component(name = "taken")]
    Taken,
    #[component(name = "limit")]
    Limit,
    #[component(name = "not-declared")]
    NotDeclared,
}

#[derive(Debug)]
struct Claim {
    name: String,
    mod_id: String,
    serial: u64,
}

/// The command names the loaded mods hold, so that no two mods share one.
/// Versions of one mod that overlap while it reloads may hold the same name.
#[derive(Default)]
pub(crate) struct CommandClaims(Mutex<Vec<Claim>>);

impl CommandClaims {
    fn claim(&self, name: &str, mod_id: &str, serial: u64) -> bool {
        let mut claims = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if claims
            .iter()
            .any(|claim| claim.name == name && claim.mod_id != mod_id)
        {
            return false;
        }
        claims.push(Claim {
            name: name.to_owned(),
            mod_id: mod_id.to_owned(),
            serial,
        });
        true
    }

    fn release(&self, serial: u64) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|claim| claim.serial != serial);
    }
}

fn is_command_name(name: &str) -> bool {
    (1..=MAX_COMMAND_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// What one instance of a mod registered and queued through `chat-control`.
#[derive(Default)]
pub(crate) struct ChatControl {
    declared: bool,
    mod_id: String,
    claims: Arc<CommandClaims>,
    serial: u64,
    commands: Vec<(String, String)>,
    feedback: Vec<String>,
    feedback_this_call: u32,
}

impl ChatControl {
    /// `declared` is whether the mod's manifest declares the `chat` hook,
    /// which registering commands needs.
    pub(crate) fn new(mod_id: &str, declared: bool, claims: &Arc<CommandClaims>) -> Self {
        Self {
            declared,
            mod_id: mod_id.to_owned(),
            claims: Arc::clone(claims),
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            commands: Vec::new(),
            feedback: Vec::new(),
            feedback_this_call: 0,
        }
    }

    fn register(&mut self, name: &str, usage: &str) -> Result<(), CommandError> {
        if !self.declared {
            return Err(CommandError::NotDeclared);
        }
        if !is_command_name(name) {
            return Err(CommandError::InvalidName);
        }
        if self.has(name) {
            return Err(CommandError::Taken);
        }
        if self.commands.len() >= MAX_COMMANDS_PER_MOD {
            return Err(CommandError::Limit);
        }
        if !self.claims.claim(name, &self.mod_id, self.serial) {
            return Err(CommandError::Taken);
        }
        let mut usage = usage.to_owned();
        truncate_at_boundary(&mut usage, MAX_USAGE_BYTES);
        self.commands.push((name.to_owned(), usage));
        Ok(())
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.commands.iter().any(|(known, _)| known == name)
    }

    pub(crate) fn commands(&self) -> impl Iterator<Item = ClientCommand> + '_ {
        self.commands.iter().map(|(name, usage)| ClientCommand {
            name: name.clone(),
            usage: usage.clone(),
            mod_id: self.mod_id.clone(),
        })
    }

    fn show(&mut self, text: &str) {
        if self.feedback_this_call >= MAX_FEEDBACK_PER_CALL
            || self.feedback.len() >= MAX_QUEUED_FEEDBACK
        {
            return;
        }
        self.feedback_this_call += 1;
        let mut line = text.to_owned();
        truncate_at_boundary(&mut line, MAX_FEEDBACK_BYTES);
        self.feedback.push(line);
    }

    pub(crate) fn reset_call(&mut self) {
        self.feedback_this_call = 0;
    }

    pub(crate) fn take_feedback(&mut self) -> Vec<String> {
        std::mem::take(&mut self.feedback)
    }

    /// Gives the command names back, when the mod stops running.
    pub(crate) fn release(&mut self) {
        self.claims.release(self.serial);
        self.commands.clear();
    }
}

impl Drop for ChatControl {
    fn drop(&mut self) {
        self.release();
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let mut control = linker.instance(&interface("chat-control"))?;
    control.func_wrap(
        "register-command",
        |mut store: StoreContextMut<'_, ModState>, (name, usage): (String, String)| {
            Ok((store.data_mut().chat.register(&name, &usage),))
        },
    )?;
    control.func_wrap(
        "feedback",
        |mut store: StoreContextMut<'_, ModState>, (text,): (String,)| {
            store.data_mut().chat.show(&text);
            Ok(())
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(id: &str, claims: &Arc<CommandClaims>) -> ChatControl {
        ChatControl::new(id, true, claims)
    }

    #[test]
    fn command_names_are_lowercase_words_up_to_the_cap() {
        let longest = "a".repeat(MAX_COMMAND_NAME_BYTES);
        for name in ["guard", "a", "x-1_y", longest.as_str()] {
            assert!(is_command_name(name), "{name}");
        }
        let too_long = "a".repeat(MAX_COMMAND_NAME_BYTES + 1);
        for name in ["", "Guard", "a b", "a/b", "é", too_long.as_str()] {
            assert!(!is_command_name(name), "{name}");
        }
    }

    #[test]
    fn a_name_belongs_to_the_first_mod_that_registers_it() {
        let claims = Arc::default();
        let mut first = control("one", &claims);
        let mut second = control("two", &claims);
        assert_eq!(first.register("guard", "<on|off>"), Ok(()));
        assert_eq!(second.register("guard", ""), Err(CommandError::Taken));
        assert_eq!(first.register("guard", ""), Err(CommandError::Taken));
        assert_eq!(second.register("Guard", ""), Err(CommandError::InvalidName));
        drop(first);
        assert_eq!(second.register("guard", ""), Ok(()));
    }

    #[test]
    fn a_mod_that_does_not_declare_chat_registers_nothing() {
        let mut control = ChatControl::new("one", false, &Arc::default());
        assert_eq!(
            control.register("guard", ""),
            Err(CommandError::NotDeclared)
        );
        assert_eq!(
            ChatControl::default().register("guard", ""),
            Err(CommandError::NotDeclared)
        );
    }

    #[test]
    fn a_mod_registers_at_most_the_cap() {
        let claims = Arc::default();
        let mut control = control("one", &claims);
        for n in 0..MAX_COMMANDS_PER_MOD {
            assert_eq!(control.register(&format!("c{n}"), ""), Ok(()));
        }
        assert_eq!(control.register("more", ""), Err(CommandError::Limit));
        assert_eq!(control.commands().count(), MAX_COMMANDS_PER_MOD);
    }

    #[test]
    fn a_version_of_a_mod_that_reloads_may_hold_the_names_of_the_old_one() {
        let claims = Arc::default();
        let mut old = control("one", &claims);
        let mut new = control("one", &claims);
        assert_eq!(old.register("guard", ""), Ok(()));
        assert_eq!(new.register("guard", ""), Ok(()));
        drop(old);
        assert_eq!(
            control("two", &claims).register("guard", ""),
            Err(CommandError::Taken)
        );
        new.release();
        assert_eq!(control("two", &claims).register("guard", ""), Ok(()));
    }

    #[test]
    fn feedback_is_bounded_per_call_and_in_the_queue() {
        let mut control = control("one", &Arc::default());
        for _ in 0..MAX_FEEDBACK_PER_CALL + 4 {
            control.show("hi");
        }
        assert_eq!(
            control.take_feedback().len(),
            MAX_FEEDBACK_PER_CALL as usize
        );
        for _ in 0..MAX_QUEUED_FEEDBACK / MAX_FEEDBACK_PER_CALL as usize + 1 {
            control.reset_call();
            for _ in 0..MAX_FEEDBACK_PER_CALL {
                control.show("hi");
            }
        }
        assert_eq!(control.take_feedback().len(), MAX_QUEUED_FEEDBACK);
        control.reset_call();
        control.show(&"é".repeat(MAX_FEEDBACK_BYTES));
        assert_eq!(control.take_feedback()[0].len(), MAX_FEEDBACK_BYTES);
    }

    #[test]
    fn a_replacement_is_cut_to_the_cap() {
        let verdict = ChatVerdict {
            result: ActionResult::Pass,
            text: Some("é".repeat(MAX_CHAT_BYTES)),
        };
        assert_eq!(
            verdict.replacement().map(|text| text.len()),
            Some(MAX_CHAT_BYTES)
        );
    }
}
