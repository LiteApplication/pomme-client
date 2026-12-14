use crate::discovery::ModPackage;
use crate::manifest::Hook;

#[derive(Debug, Default)]
pub struct ModHost {
    mods: Vec<ModPackage>,
}

impl ModHost {
    #[must_use]
    pub fn new(mods: Vec<ModPackage>) -> Self {
        Self { mods }
    }

    /// Whether some mod declares `hook`; call sites guard on this so an unused
    /// hook costs one branch.
    #[must_use]
    pub fn wants(&self, hook: Hook) -> bool {
        self.mods.iter().any(|m| m.manifest.declares(hook))
    }

    pub fn dispatch(&mut self, hook: Hook) {
        for _package in self.mods.iter().filter(|m| m.manifest.declares(hook)) {
            // TODO: call the mod's export once the wasm runtime exists.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::ModSource;
    use crate::manifest::Manifest;

    fn package(hooks: &str) -> ModPackage {
        let json = format!(
            r#"{{"schemaVersion":1,"id":"sample","version":"1.0.0","wasm":"mod.wasm","hooks":[{hooks}]}}"#
        );
        ModPackage {
            manifest: Manifest::parse(&json).unwrap(),
            source: ModSource::Folder("sample".into()),
        }
    }

    #[test]
    fn empty_host_wants_nothing() {
        let host = ModHost::default();
        assert!(!host.wants(Hook::BuildView));
        assert!(!host.wants(Hook::Events));
    }

    #[test]
    fn wants_only_declared_hooks() {
        let mut host = ModHost::new(vec![package(r#""build_view""#)]);
        assert!(host.wants(Hook::BuildView));
        assert!(!host.wants(Hook::FilterInput));
        host.dispatch(Hook::BuildView);
    }
}
