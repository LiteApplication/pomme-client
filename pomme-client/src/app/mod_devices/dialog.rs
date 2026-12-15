use std::path::PathBuf;

use pomme_mods::{FilePicker, PickKind};

use super::process_session_available;

/// The operating system's file dialog (the desktop portal on Linux).
pub(super) struct SystemDialog;

impl FilePicker for SystemDialog {
    fn available(&self) -> bool {
        process_session_available()
    }

    fn pick(&self, title: &str, kind: PickKind) -> Option<PathBuf> {
        let dialog = rfd::FileDialog::new().set_title(title);
        match kind {
            PickKind::File => dialog.pick_file(),
            PickKind::Folder => dialog.pick_folder(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_follows_the_session() {
        assert_eq!(SystemDialog.available(), process_session_available());
    }
}
