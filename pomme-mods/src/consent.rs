use crate::manifest::Capability;
use crate::signature::Verification;

/// A capability a mod tried to use before the player decided on it. A request
/// for `network.server` or `network.host` carries what it is for: the name of
/// the server, or the address of the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentRequest {
    pub mod_id: String,
    pub capability: Capability,
    pub subject: Option<String>,
}

/// How hard the prompt warns, from the signature of the mod. It never decides
/// whether the player may allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Notice,
    Caution,
    Warning,
}

/// What a consent prompt says: the mod and the exact thing it asks for, and
/// what the signature shows about the mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentPrompt {
    pub request: ConsentRequest,
    pub severity: Severity,
    pub title: String,
    pub lines: Vec<String>,
    pub allow_label: &'static str,
    pub deny_label: &'static str,
}

fn short_key(key_id: &str) -> &str {
    let end = key_id
        .char_indices()
        .nth(12)
        .map_or(key_id.len(), |(at, _)| at);
    &key_id[..end]
}

fn subject(request: &ConsentRequest) -> &str {
    request.subject.as_deref().unwrap_or("an unknown host")
}

fn ask(request: &ConsentRequest, mod_name: &str) -> String {
    match request.capability {
        Capability::AudioCapture => format!("{mod_name} wants to use your microphone"),
        Capability::VideoCapture => format!("{mod_name} wants to use your camera"),
        Capability::NetworkServer => {
            format!("{mod_name} wants to connect to the server you joined")
        }
        Capability::NetworkHost => format!("{mod_name} wants to connect to {}", subject(request)),
        Capability::AudioPlayback => format!("{mod_name} wants to play sound"),
        Capability::FilesPick => format!("{mod_name} wants to open a file you pick"),
    }
}

fn allows(request: &ConsentRequest) -> String {
    match request.capability {
        Capability::AudioCapture => {
            "It will receive what your microphone records, while it is recording.".to_owned()
        }
        Capability::VideoCapture => {
            "It will receive the pictures your camera records, while it is recording.".to_owned()
        }
        Capability::NetworkServer | Capability::NetworkHost => format!(
            "It will be able to send and receive TCP and UDP data with {} on any port.",
            subject(request)
        ),
        Capability::AudioPlayback => "It will play sound at places it chooses.".to_owned(),
        Capability::FilesPick => "It will read the file or folder you pick.".to_owned(),
    }
}

/// The prompt for `request` from a mod called `mod_name` whose package shows
/// `verification`; `None` for a mod whose signature does not match, which is
/// refused without asking.
#[must_use]
pub fn prompt(
    request: ConsentRequest,
    mod_name: &str,
    verification: &Verification,
) -> Option<ConsentPrompt> {
    let (severity, signature, allow_label) = match verification {
        Verification::Trusted { key_id, label } => (
            Severity::Notice,
            format!(
                "Signed by {}, a key you trust.",
                label.as_deref().unwrap_or_else(|| short_key(key_id))
            ),
            "Allow",
        ),
        Verification::Untrusted { key_id } => (
            Severity::Caution,
            format!(
                "Signed by key {}, which you have not trusted: the author is unknown to you.",
                short_key(key_id)
            ),
            "Allow",
        ),
        Verification::Unsigned => (
            Severity::Warning,
            "Not signed: nothing vouches for this file or who wrote it.".to_owned(),
            "Allow anyway",
        ),
        Verification::Invalid(_) => return None,
    };
    let lines = vec![
        allows(&request),
        signature,
        "A signature only tells you who made the mod. You decide what it may use, and can take it back in the Mods screen.".to_owned(),
    ];
    Some(ConsentPrompt {
        title: ask(&request, mod_name),
        request,
        severity,
        lines,
        allow_label,
        deny_label: "Deny",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signature::InvalidSignature;

    fn request(capability: Capability, subject: Option<&str>) -> ConsentRequest {
        ConsentRequest {
            mod_id: "voice".to_owned(),
            capability,
            subject: subject.map(str::to_owned),
        }
    }

    fn said(prompt: &ConsentPrompt) -> String {
        format!("{} {}", prompt.title, prompt.lines.join(" "))
    }

    #[test]
    fn the_prompt_names_the_mod_and_the_exact_thing() {
        let trusted = Verification::Unsigned;
        let microphone = prompt(
            request(Capability::AudioCapture, None),
            "Voice Chat",
            &trusted,
        )
        .unwrap();
        assert_eq!(microphone.title, "Voice Chat wants to use your microphone");
        let camera = prompt(request(Capability::VideoCapture, None), "Mirror", &trusted).unwrap();
        assert_eq!(camera.title, "Mirror wants to use your camera");
        let host = prompt(
            request(Capability::NetworkHost, Some("203.0.113.5")),
            "Voice Chat",
            &trusted,
        )
        .unwrap();
        assert_eq!(host.title, "Voice Chat wants to connect to 203.0.113.5");
        assert!(said(&host).contains("with 203.0.113.5 on any port"));
        let server = prompt(
            request(Capability::NetworkServer, Some("mc.example.com")),
            "Voice Chat",
            &trusted,
        )
        .unwrap();
        assert!(said(&server).contains("with mc.example.com on any port"));
    }

    #[test]
    fn the_signature_state_sets_the_wording_and_the_severity() {
        let ask = || request(Capability::AudioCapture, None);
        let trusted = prompt(
            ask(),
            "Voice",
            &Verification::Trusted {
                key_id: "abcdef0123456789".to_owned(),
                label: Some("Alice".to_owned()),
            },
        )
        .unwrap();
        assert_eq!(trusted.severity, Severity::Notice);
        assert!(said(&trusted).contains("Signed by Alice, a key you trust."));
        assert_eq!(trusted.allow_label, "Allow");

        let untrusted = prompt(
            ask(),
            "Voice",
            &Verification::Untrusted {
                key_id: "abcdef0123456789".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(untrusted.severity, Severity::Caution);
        assert!(said(&untrusted).contains("author is unknown to you"));
        assert!(said(&untrusted).contains("abcdef012345"));

        let unsigned = prompt(ask(), "Voice", &Verification::Unsigned).unwrap();
        assert_eq!(unsigned.severity, Severity::Warning);
        assert!(said(&unsigned).contains("nothing vouches for this file"));
        assert_eq!(unsigned.allow_label, "Allow anyway");
        assert!(trusted.severity < untrusted.severity && untrusted.severity < unsigned.severity);
    }

    #[test]
    fn a_trusted_key_without_a_label_is_named_by_its_id() {
        let prompt = prompt(
            request(Capability::AudioCapture, None),
            "Voice",
            &Verification::Trusted {
                key_id: "abcdef0123456789".to_owned(),
                label: None,
            },
        )
        .unwrap();
        assert!(said(&prompt).contains("Signed by abcdef012345, a key you trust."));
    }

    #[test]
    fn a_signature_that_does_not_match_gets_no_prompt() {
        let invalid = Verification::Invalid(InvalidSignature::BadSignature);
        assert!(prompt(request(Capability::AudioCapture, None), "Voice", &invalid).is_none());
    }

    #[test]
    fn every_prompt_says_a_signature_grants_nothing() {
        let key_id = "abcdef0123456789".to_owned();
        for verification in [
            Verification::Unsigned,
            Verification::Untrusted {
                key_id: key_id.clone(),
            },
            Verification::Trusted {
                key_id,
                label: None,
            },
        ] {
            let prompt = prompt(
                request(Capability::AudioCapture, None),
                "Voice",
                &verification,
            )
            .unwrap();
            assert!(said(&prompt).contains("A signature only tells you who made the mod"));
        }
    }
}
