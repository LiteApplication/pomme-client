//! Chat and client commands. A mod may stop or rewrite the lines the player
//! sends and receives, register commands of its own that run on the client,
//! and show lines in the local chat. Needs the `chat` hook.
//!
//! `allow_*` listeners answer whether the line goes on; `modify_*` listeners
//! may change its text, and run after every `allow_*` listener of the mod
//! allowed it. A command is sent without its slash.

use std::cell::RefCell;

use crate::ActionResult;
use crate::bindings::exports::pomme::mods::chat as wire;
use crate::bindings::pomme::mods::chat_control;
use crate::events::{ClientReceiveMessageEvents, HOOK_CHAT, allow_listener, cancellable, fail};

mirror! {
    wire::ChatKind =>
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum ChatKind {
        Game,
        Chat,
    }
}

mirror! {
    wire::SendKind =>
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum SendKind {
        Message,
        Command,
    }
}

mirror! {
    wire::Received =>
    /// A line that arrived.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Received {
        pub text: String,
        pub sender: Option<String>,
        pub kind: ChatKind,
    }
}

mirror! {
    wire::Sent =>
    /// A line the player is sending; a command is without its slash.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Sent {
        pub text: String,
        pub kind: SendKind,
    }
}

pub struct ClientSendMessageEvents;
pub struct ClientCommandRegistrationCallback;

cancellable!(
    /// The player is sending a chat message. Return `false` to stop it. Needs
    /// the `chat` hook.
    ClientSendMessageEvents::allow_chat -> AllowSendChat, Some(HOOK_CHAT),
    (message: &Sent) -> bool, observed (message: &Sent)
);
cancellable!(
    /// The player is sending a command, without its slash. Return `false` to
    /// stop it. Needs the `chat` hook.
    ClientSendMessageEvents::allow_command -> AllowSendCommand, Some(HOOK_CHAT),
    (message: &Sent) -> bool, observed (message: &Sent)
);
cancellable!(
    /// A chat message is about to be sent: change its text. Needs the `chat`
    /// hook.
    ClientSendMessageEvents::modify_chat -> ModifySendChat, Some(HOOK_CHAT),
    (message: &mut Sent) -> Modified, observed (message: &Sent)
);
cancellable!(
    /// A command is about to be sent: change its text. Needs the `chat` hook.
    ClientSendMessageEvents::modify_command -> ModifySendCommand, Some(HOOK_CHAT),
    (message: &mut Sent) -> Modified, observed (message: &Sent)
);
cancellable!(
    /// A system message arrived. Return `false` to hide it. Needs the `chat`
    /// hook.
    ClientReceiveMessageEvents::allow_game -> AllowGameMessage, Some(HOOK_CHAT),
    (message: &Received) -> bool, observed (message: &Received)
);
cancellable!(
    /// A player's chat message arrived. Return `false` to hide it. Needs the
    /// `chat` hook.
    ClientReceiveMessageEvents::allow_chat -> AllowReceiveChat, Some(HOOK_CHAT),
    (message: &Received) -> bool, observed (message: &Received)
);
cancellable!(
    /// A system message is about to be shown: change its text. Needs the
    /// `chat` hook.
    ClientReceiveMessageEvents::modify_game -> ModifyGameMessage, Some(HOOK_CHAT),
    (message: &mut Received) -> Modified, observed (message: &Received)
);
cancellable!(
    /// A player's chat message is about to be shown: change its text. Needs
    /// the `chat` hook.
    ClientReceiveMessageEvents::modify_chat -> ModifyReceiveChat, Some(HOOK_CHAT),
    (message: &mut Received) -> Modified, observed (message: &Received)
);

/// A client command being run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandContext {
    pub name: String,
    /// What follows the name, without the space after it.
    pub args: String,
}

type Handler = Box<dyn Fn(&CommandContext) -> Result<(), String>>;

/// The commands a mod adds while it registers.
#[derive(Default)]
pub struct CommandRegistry {
    commands: Vec<(String, String, Handler)>,
}

impl CommandRegistry {
    /// Adds `/<name>`. `usage` is what the player is shown for it. A name is
    /// `[a-z0-9_-]{1,32}` and belongs to the first mod that registers it;
    /// registration fails when it is taken. A handler's `Err` is shown to the
    /// player.
    pub fn register(
        &mut self,
        name: &str,
        usage: &str,
        handler: impl Fn(&CommandContext) -> Result<(), String> + 'static,
    ) {
        self.commands
            .push((name.to_owned(), usage.to_owned(), Box::new(handler)));
    }
}

type Modified = ();
type Listener = Box<dyn Fn(&mut CommandRegistry)>;

thread_local! {
    static COMMANDS: RefCell<Vec<(String, Handler)>> = const { RefCell::new(Vec::new()) };
    static LISTENERS: RefCell<Vec<Listener>> = const { RefCell::new(Vec::new()) };
}

impl ClientCommandRegistrationCallback {
    #[must_use]
    pub fn event() -> CommandRegistration {
        CommandRegistration
    }
}

/// Where a mod adds its commands. Needs the `chat` hook.
#[derive(Clone, Copy)]
pub struct CommandRegistration;

impl CommandRegistration {
    pub fn register(self, listener: impl Fn(&mut CommandRegistry) + 'static) {
        if !allow_listener("ClientCommandRegistrationCallback", Some(HOOK_CHAT)) {
            return;
        }
        LISTENERS.with_borrow_mut(|listeners| listeners.push(Box::new(listener)));
    }
}

/// Runs the registration listeners, once the mod's own `register` has run.
pub(crate) fn register_commands() {
    let mut registry = CommandRegistry::default();
    LISTENERS.with_borrow(|listeners| {
        listeners
            .iter()
            .for_each(|listener| listener(&mut registry))
    });
    for (name, usage, handler) in registry.commands {
        match chat_control::register_command(&name, &usage) {
            Ok(()) => COMMANDS.with_borrow_mut(|commands| commands.push((name, handler))),
            Err(error) => fail(format!("registers the command /{name}: {error:?}")),
        }
    }
}

/// Shows `text` in the local chat, to the player only. A call may show a few
/// lines and a frame a few more; the host drops the rest.
pub fn feedback(text: &str) {
    chat_control::feedback(text);
}

pub(crate) fn run_command(name: String, args: String) -> Result<(), String> {
    let context = CommandContext { name, args };
    COMMANDS.with_borrow(|commands| {
        commands
            .iter()
            .find(|(name, _)| *name == context.name)
            .map_or_else(
                || Err(format!("unknown command /{}", context.name)),
                |(_, handler)| handler(&context),
            )
    })
}

/// The answer for a line and, when a mod changed it, its new text.
type Verdict = (ActionResult, Option<String>);

fn pass(text: Option<String>) -> Verdict {
    (ActionResult::Pass, text)
}

fn changed(original: &str, text: String) -> Option<String> {
    (text != original).then_some(text)
}

pub(crate) fn dispatch_send(mut sent: Sent, cancelled_by: Option<String>) -> Verdict {
    let command = sent.kind == SendKind::Command;
    if let Some(by) = cancelled_by {
        if command {
            ClientSendMessageEvents::allow_command().notify(&sent, &by);
        } else {
            ClientSendMessageEvents::allow_chat().notify(&sent, &by);
        }
        return pass(None);
    }
    let allowed = if command {
        ClientSendMessageEvents::allow_command().invoke(&sent)
    } else {
        ClientSendMessageEvents::allow_chat().invoke(&sent)
    };
    if !allowed {
        return (ActionResult::Fail, None);
    }
    let original = sent.text.clone();
    if command {
        ClientSendMessageEvents::modify_command().invoke(&mut sent);
    } else {
        ClientSendMessageEvents::modify_chat().invoke(&mut sent);
    }
    pass(changed(&original, sent.text))
}

pub(crate) fn dispatch_received(mut received: Received, cancelled_by: Option<String>) -> Verdict {
    let game = received.kind == ChatKind::Game;
    if let Some(by) = cancelled_by {
        if game {
            ClientReceiveMessageEvents::allow_game().notify(&received, &by);
        } else {
            ClientReceiveMessageEvents::allow_chat().notify(&received, &by);
        }
        return pass(None);
    }
    let allowed = if game {
        ClientReceiveMessageEvents::allow_game().invoke(&received)
    } else {
        ClientReceiveMessageEvents::allow_chat().invoke(&received)
    };
    if !allowed {
        return (ActionResult::Fail, None);
    }
    let original = received.text.clone();
    if game {
        ClientReceiveMessageEvents::modify_game().invoke(&mut received);
    } else {
        ClientReceiveMessageEvents::modify_chat().invoke(&mut received);
    }
    pass(changed(&original, received.text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::begin;

    fn send(text: &str, kind: SendKind) -> Verdict {
        let text = text.to_owned();
        dispatch_send(Sent { text, kind }, None)
    }

    fn received(text: &str, kind: ChatKind) -> Received {
        Received {
            text: text.to_owned(),
            sender: None,
            kind,
        }
    }

    fn receive(text: &str, kind: ChatKind) -> Verdict {
        dispatch_received(received(text, kind), None)
    }

    #[test]
    fn an_allow_listener_that_says_no_cancels_without_a_text() {
        begin("demo", &["chat"], &[]);
        ClientSendMessageEvents::allow_chat().register(|message| !message.text.contains("bad"));
        assert_eq!(
            send("a bad word", SendKind::Message),
            (ActionResult::Fail, None)
        );
        assert_eq!(send("fine", SendKind::Message), (ActionResult::Pass, None));
    }

    #[test]
    fn chat_and_commands_use_their_own_events() {
        begin("demo", &["chat"], &[]);
        ClientSendMessageEvents::allow_chat().register(|_| false);
        ClientSendMessageEvents::modify_command().register(|message| message.text.push_str(" now"));
        assert_eq!(send("home", SendKind::Message).0, ActionResult::Fail);
        assert_eq!(
            send("home", SendKind::Command),
            (ActionResult::Pass, Some("home now".to_owned()))
        );
    }

    #[test]
    fn modify_listeners_pass_the_text_on_and_an_unchanged_text_is_not_returned() {
        begin("demo", &["chat"], &[]);
        let event = ClientReceiveMessageEvents::modify_game();
        event.register(|message| message.text.make_ascii_uppercase());
        event.register(|message| message.text.push('!'));
        assert_eq!(receive("hi", ChatKind::Game).1.as_deref(), Some("HI!"));
        assert_eq!(receive("hi", ChatKind::Chat).1, None);
    }

    #[test]
    fn a_cancelled_line_only_tells_the_cancelled_listeners() {
        use std::cell::RefCell;
        use std::rc::Rc;

        begin("demo", &["chat"], &[]);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let told = Rc::clone(&seen);
        let event = ClientReceiveMessageEvents::allow_game();
        event.register(|_| false);
        event.register_cancelled(move |message, by| {
            told.borrow_mut().push(format!("{by}: {}", message.text));
        });
        let line = received("hi", ChatKind::Game);
        let verdict = dispatch_received(line, Some("guard".to_owned()));
        assert_eq!(verdict.0, ActionResult::Pass);
        assert_eq!(*seen.borrow(), ["guard: hi"]);
    }
}
