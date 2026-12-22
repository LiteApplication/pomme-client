//! Chat with mods: the lines the player sends, which a client command or a
//! `chat` mod may take or change, and the lines received, which a mod may
//! hide or rewrite before they show.

use pomme_mods::{ChatKind, Hook, ModHost, ReceivedChat, SendKind, SentChat};

use crate::chat_component::{Component, ComponentText};
use crate::net::NetworkEvent;
use crate::ui::chat::{ChatMessageSource, ChatState};
use crate::ui::common::WHITE;
use crate::ui::text::TextSpan;

/// Vanilla's `ChatFormatting.RED`, the color of a command's error.
const COMMAND_ERROR_RED: [f32; 4] = [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0];

/// What becomes of a line the player submitted.
#[derive(Debug, PartialEq, Eq)]
pub enum Outgoing {
    /// The line goes to the server, as changed by the mods.
    Send(String),
    /// A mod took the line, so nothing is sent. A client command that failed
    /// has its message here.
    Taken(Option<String>),
}

/// Runs a client command or asks the mods about the line, as Fabric does:
/// a client command goes before any command of the server's.
pub fn outgoing(mods: &mut ModHost, line: String) -> Outgoing {
    if !mods.wants(Hook::Chat) {
        return Outgoing::Send(line);
    }
    let command = line.strip_prefix('/');
    if let Some(command) = command
        && let Some(run) = mods.run_client_command(command)
    {
        return Outgoing::Taken(run.result.err());
    }
    let (kind, text) = match command {
        Some(command) => (SendKind::Command, command),
        None => (SendKind::Message, line.as_str()),
    };
    let sent = mods.chat_send(&SentChat {
        text: text.to_owned(),
        kind,
    });
    if sent.outcome.consumed() || sent.text.is_empty() {
        return Outgoing::Taken(None);
    }
    Outgoing::Send(match kind {
        SendKind::Command => format!("/{}", sent.text),
        SendKind::Message => sent.text,
    })
}

/// The line a failed client command shows.
pub fn command_error(message: String) -> Vec<TextSpan> {
    vec![TextSpan::new(message, COMMAND_ERROR_RED)]
}

/// Asks the mods about a received chat message and applies their answer to
/// it: a rewritten message carries its new text, plain. Returns whether it
/// is shown.
pub fn filter_received(mods: &mut ModHost, event: &mut NetworkEvent) -> bool {
    let NetworkEvent::ChatMessage {
        component,
        secure_component,
        sender_uuid,
        source,
        ..
    } = event
    else {
        return true;
    };
    if !mods.wants(Hook::Chat) {
        return true;
    }
    let text = component.plain_text();
    let answer = mods.chat_received(&ReceivedChat {
        text: text.clone(),
        sender: sender_uuid.map(|uuid| uuid.to_string()),
        kind: match source {
            ChatMessageSource::Player => ChatKind::Chat,
            ChatMessageSource::SystemServer | ChatMessageSource::SystemClient => ChatKind::Game,
        },
    });
    if answer.outcome.consumed() {
        return false;
    }
    if answer.text != text {
        **component = Component::text(answer.text.clone());
        if let Some(secure) = secure_component {
            **secure = Component::text(answer.text);
        }
    }
    true
}

/// A hidden signed message is never shown, but the chat still owes the
/// server its acknowledgement, as for a fully filtered one.
pub fn hide(chat: &mut ChatState, signature: Option<[u8; 256]>) {
    if signature.is_some() {
        chat.push_fully_filtered(signature);
    }
}

/// Hands the chat the names of the client commands the mods registered.
pub fn sync_commands(mods: &ModHost, chat: &mut ChatState) {
    let names = if mods.wants(Hook::Chat) {
        mods.client_commands()
            .into_iter()
            .map(|command| command.name)
            .collect()
    } else {
        Vec::new()
    };
    chat.set_client_commands(names);
}

/// The lines mods asked to show, as the game's own messages.
pub fn show_feedback(mods: &mut ModHost, chat: &mut ChatState) {
    if !mods.wants(Hook::Chat) {
        return;
    }
    for line in mods.take_feedback() {
        chat.push_message(vec![TextSpan::new(line, WHITE)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::mod_examples;

    #[test]
    fn with_no_mods_every_line_goes_out_as_typed() {
        let mut mods = ModHost::default();
        for line in ["hello", "/gamemode creative", "/guard on"] {
            assert_eq!(
                outgoing(&mut mods, line.to_owned()),
                Outgoing::Send(line.to_owned())
            );
        }
    }

    fn game_message(text: &str) -> NetworkEvent {
        NetworkEvent::ChatMessage {
            component: Box::new(Component::text(text.to_owned())),
            secure_component: None,
            missing_profile_component: None,
            signature: None,
            sender_uuid: None,
            signed_body: None,
            source: ChatMessageSource::SystemServer,
            tag: None,
        }
    }

    #[test]
    #[ignore = "builds the guard example for wasm32-wasip2"]
    fn a_loaded_mod_blocks_a_forbidden_line_and_rewrites_a_received_message() {
        let (_dir, mut mods) = mod_examples::loaded("guard", &[]);
        assert_eq!(
            outgoing(&mut mods, "this is forbidden".to_owned()),
            Outgoing::Taken(None)
        );
        assert_eq!(
            outgoing(&mut mods, "this is fine".to_owned()),
            Outgoing::Send("this is fine".to_owned())
        );
        let mut shout = game_message("[shout] hello there");
        assert!(filter_received(&mut mods, &mut shout));
        let NetworkEvent::ChatMessage { component, .. } = &shout else {
            panic!("a chat message");
        };
        assert_eq!(component.plain_text(), "[SHOUT] HELLO THERE");
        let mut quiet = game_message("quiet");
        assert!(filter_received(&mut mods, &mut quiet));
        let NetworkEvent::ChatMessage { component, .. } = &quiet else {
            panic!("a chat message");
        };
        assert_eq!(component.plain_text(), "quiet");
    }

    #[test]
    fn hiding_an_unsigned_message_leaves_nothing_behind() {
        let mut chat = ChatState::new();
        hide(&mut chat, None);
        assert!(!chat.is_open());
    }

    #[test]
    fn a_failed_command_is_red() {
        let spans = command_error("no such thing".to_owned());
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "no such thing");
        assert_eq!(spans[0].color, COMMAND_ERROR_RED);
    }
}
