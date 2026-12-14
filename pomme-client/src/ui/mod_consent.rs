//! The prompt a mod raises the first time it uses a capability the player has
//! not decided on. It names the mod and the exact thing, warns by what the
//! signature shows, and grants nothing until a button is clicked.

use pomme_mods::{ConsentPrompt, ConsentRequest, Severity};

use crate::chat_component::Component;
use crate::renderer::pipelines::menu_overlay::MenuElement;
use crate::ui::common;
use crate::ui::confirm_screen::{CONFIRM_BUTTON_WIDTH, ConfirmScreen};
use crate::ui::text::TextSpan;

/// `ChatFormatting.YELLOW`.
const YELLOW: u32 = 0xFFFF55;
/// `ChatFormatting.RED`.
const RED: u32 = 0xFF5555;

pub struct ModConsentPrompt {
    prompt: ConsentPrompt,
    pub answer: Option<bool>,
    buttons: Vec<[f32; 4]>,
}

impl ModConsentPrompt {
    pub fn new(prompt: ConsentPrompt) -> Self {
        Self {
            prompt,
            answer: None,
            buttons: Vec::new(),
        }
    }

    pub fn request(&self) -> &ConsentRequest {
        &self.prompt.request
    }

    fn confirm_screen(&self) -> ConfirmScreen {
        let mut title = Component::text(&self.prompt.title);
        title.style.color = match self.prompt.severity {
            Severity::Notice => None,
            Severity::Caution => Some(YELLOW),
            Severity::Warning => Some(RED),
        };
        title.style.bold = Some(self.prompt.severity == Severity::Warning);
        ConfirmScreen {
            title,
            message: Component::text(self.prompt.lines.join(" ")),
            warning: None,
            buttons: vec![
                (self.prompt.allow_label, CONFIRM_BUTTON_WIDTH),
                (self.prompt.deny_label, CONFIRM_BUTTON_WIDTH),
            ],
        }
    }

    /// Draws the prompt; a click on one of last frame's buttons answers it.
    /// Whether a button was clicked.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        elements: &mut Vec<MenuElement>,
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        cursor: (f32, f32),
        clicked: bool,
        width0: &dyn Fn(&[TextSpan]) -> f32,
    ) -> bool {
        let pressed = clicked
            .then(|| {
                self.buttons
                    .iter()
                    .position(|rect| common::hit_test(cursor, *rect))
            })
            .flatten();
        self.buttons = self
            .confirm_screen()
            .push(elements, cursor, screen_w, screen_h, gs, width0);
        if let Some(button) = pressed {
            self.answer = Some(button == 0);
        }
        pressed.is_some()
    }
}

#[cfg(test)]
mod tests {
    use pomme_mods::{Capability, Verification, consent_prompt};

    use super::*;

    fn prompt(verification: &Verification) -> ModConsentPrompt {
        let request = ConsentRequest {
            mod_id: "voice".to_owned(),
            capability: Capability::AudioCapture,
            subject: None,
        };
        let prompt = consent_prompt(request, "Voice Chat", verification).expect("a prompt");
        ModConsentPrompt::new(prompt)
    }

    #[test]
    fn the_screen_names_the_mod_and_the_thing_and_offers_two_answers() {
        let screen = prompt(&Verification::Unsigned).confirm_screen();
        let title = format!("{:?}", screen.title.content);
        assert!(
            title.contains("Voice Chat") && title.contains("microphone"),
            "{title}"
        );
        assert_eq!(screen.buttons.len(), 2);
        assert_eq!(screen.buttons[0].0, "Allow anyway");
        assert_eq!(screen.buttons[1].0, "Deny");
    }

    #[test]
    fn the_title_warns_harder_for_less_trusted_mods() {
        let untrusted = Verification::Untrusted {
            key_id: "abcdefabcdefabcdef".to_owned(),
        };
        let trusted = Verification::Trusted {
            key_id: "abcdefabcdefabcdef".to_owned(),
            label: None,
        };
        assert_eq!(prompt(&trusted).confirm_screen().title.style.color, None);
        assert_eq!(
            prompt(&untrusted).confirm_screen().title.style.color,
            Some(YELLOW)
        );
        assert_eq!(
            prompt(&Verification::Unsigned)
                .confirm_screen()
                .title
                .style
                .color,
            Some(RED)
        );
    }

    #[test]
    fn nothing_is_answered_until_a_button_is_clicked() {
        let mut prompt = prompt(&Verification::Unsigned);
        let mut elements = Vec::new();
        let width =
            |spans: &[TextSpan]| spans.iter().map(|span| span.text.len() as f32 * 6.0).sum();
        prompt.build(&mut elements, 800.0, 600.0, 2.0, (0.0, 0.0), false, &width);
        assert_eq!(prompt.answer, None);
        let [x, y, w, h] = prompt.buttons[1];
        let clicked = prompt.build(
            &mut elements,
            800.0,
            600.0,
            2.0,
            (x + w / 2.0, y + h / 2.0),
            true,
            &width,
        );
        assert!(clicked);
        assert_eq!(prompt.answer, Some(false));
    }
}
