use std::io;

use thiserror::Error;

use super::{
    Capability, ConsentPrompt, ConsentRequest, Devices, GrantState, Manifest, ModHost,
    PlaybackEvent, ServerEndpoint, Verification, prompt,
};

#[derive(Debug, Error)]
pub enum GrantError {
    #[error("no such mod")]
    Unknown,
    #[error("the signature of the mod does not match its files")]
    Refused,
    #[error("the mod does not declare {0}")]
    NotDeclared(&'static str),
    #[error("network.host is decided for each host")]
    PerHost,
    #[error("the decision could not be saved: {0}")]
    Save(#[from] io::Error),
}

/// Where a capability stands for a mod, as the mod list shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Granted,
    Denied,
    /// The mod has not used it yet, so the player was not asked.
    Unasked,
    /// Needs no prompt, and the player has not turned it off.
    Automatic,
    /// The signature does not match the files, so nothing is granted.
    Refused,
}

/// One capability a mod declares, with the hosts the player decided on for
/// `network.host`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityStatus {
    pub capability: Capability,
    pub access: Access,
    pub hosts: Vec<(String, GrantState)>,
}

impl ModHost {
    fn subject(&self, mod_id: &str) -> Option<(&Manifest, &Verification)> {
        self.mods
            .iter()
            .map(|loaded| (&loaded.package.manifest, &loaded.verification))
            .chain(
                self.inactive
                    .iter()
                    .map(|inactive| (&inactive.package.manifest, &inactive.verification)),
            )
            .find(|(manifest, _)| manifest.id == mod_id)
    }

    /// The capabilities a mod, running or not, declares, with the player's
    /// decisions; empty for a mod that is not installed.
    #[must_use]
    pub fn capabilities(&self, mod_id: &str) -> Vec<CapabilityStatus> {
        let Some((manifest, verification)) = self.subject(mod_id) else {
            return Vec::new();
        };
        let signer = verification.key_id();
        let refused = matches!(verification, Verification::Invalid(_));
        manifest
            .capabilities
            .iter()
            .map(|&capability| {
                let state = self
                    .grants
                    .read(|store| store.capability(mod_id, signer, capability));
                let access = match state {
                    _ if refused => Access::Refused,
                    Some(GrantState::Granted) => Access::Granted,
                    Some(GrantState::Denied) => Access::Denied,
                    None if capability.asks_consent() => Access::Unasked,
                    None => Access::Automatic,
                };
                let hosts = if capability == Capability::NetworkHost {
                    self.grants.read(|store| {
                        store
                            .hosts(mod_id, signer)
                            .map(|(host, state)| (host.to_owned(), state))
                            .collect()
                    })
                } else {
                    Vec::new()
                };
                CapabilityStatus {
                    capability,
                    access,
                    hosts,
                }
            })
            .collect()
    }

    fn check_decision(
        &self,
        mod_id: &str,
        capability: Capability,
        allow: bool,
    ) -> Result<Option<String>, GrantError> {
        let (manifest, verification) = self.subject(mod_id).ok_or(GrantError::Unknown)?;
        if !manifest.capabilities.contains(&capability) {
            return Err(GrantError::NotDeclared(capability.name()));
        }
        if allow && matches!(verification, Verification::Invalid(_)) {
            return Err(GrantError::Refused);
        }
        Ok(verification.key_id().map(str::to_owned))
    }

    fn forget_asked(&self, mod_id: &str, capability: Capability, subject: Option<&str>) {
        self.grants.forget_pending(|request| {
            request.mod_id == mod_id
                && request.capability == capability
                && (subject.is_none() || request.subject.as_deref() == subject)
        });
    }

    /// Records the player's decision about a capability: `Granted`, `Denied`,
    /// or `None` to be asked again. A decision against it takes back what the
    /// mod holds of it at once. Returns `true` when the mod holds sockets that
    /// only a restart closes: the caller unloads it and loads it again.
    /// `network.host` is decided per host, see `set_host_grant`.
    pub fn set_capability(
        &mut self,
        mod_id: &str,
        capability: Capability,
        state: Option<GrantState>,
    ) -> Result<bool, GrantError> {
        if capability == Capability::NetworkHost {
            return Err(GrantError::PerHost);
        }
        let signer = self.check_decision(mod_id, capability, state == Some(GrantState::Granted))?;
        let before = self
            .grants
            .read(|store| store.capability(mod_id, signer.as_deref(), capability));
        self.grants.update(|store| {
            store.set_capability(mod_id, signer.as_deref(), capability, state);
        })?;
        self.forget_asked(mod_id, capability, None);
        let taken_back = before == Some(GrantState::Granted) && state != Some(GrantState::Granted);
        if taken_back {
            self.release(mod_id, capability);
        }
        Ok(taken_back && capability == Capability::NetworkServer)
    }

    /// The same for one host of `network.host`, named as its IP address.
    pub fn set_host_grant(
        &mut self,
        mod_id: &str,
        host: &str,
        state: Option<GrantState>,
    ) -> Result<bool, GrantError> {
        let signer = self.check_decision(
            mod_id,
            Capability::NetworkHost,
            state == Some(GrantState::Granted),
        )?;
        let before = self
            .grants
            .read(|store| store.host(mod_id, signer.as_deref(), host));
        self.grants.update(|store| {
            store.set_host(mod_id, signer.as_deref(), host, state);
        })?;
        self.forget_asked(mod_id, Capability::NetworkHost, Some(host));
        Ok(before == Some(GrantState::Granted) && state != Some(GrantState::Granted))
    }

    fn release(&mut self, mod_id: &str, capability: Capability) {
        if let Some(loaded) = self.mods.iter_mut().find(|loaded| loaded.id() == mod_id) {
            loaded.store.data_mut().release(capability);
        }
    }

    /// The prompts for what mods asked and the player has not decided yet,
    /// oldest first. Each one grants nothing until `answer_consent`.
    #[must_use]
    pub fn consent_prompts(&self) -> Vec<ConsentPrompt> {
        self.grants
            .pending()
            .into_iter()
            .filter_map(|request| {
                let (manifest, verification) = self.subject(&request.mod_id)?;
                prompt(request, manifest.display_name(), verification)
            })
            .collect()
    }

    /// Records the answer to a prompt. `Ok(true)` when the mod must be
    /// restarted, as for `set_capability`.
    pub fn answer_consent(
        &mut self,
        request: &ConsentRequest,
        allow: bool,
    ) -> Result<bool, GrantError> {
        let state = Some(if allow {
            GrantState::Granted
        } else {
            GrantState::Denied
        });
        match (request.capability, request.subject.as_deref()) {
            (Capability::NetworkHost, Some(host)) => {
                self.set_host_grant(&request.mod_id, host, state)
            }
            (capability, _) => self.set_capability(&request.mod_id, capability, state),
        }
    }

    /// The server the player joined, or `None` after leaving it.
    pub fn set_server(&mut self, server: Option<ServerEndpoint>) {
        self.grants.set_server(server);
    }

    /// Replaces the microphone, camera and file dialog that mods use.
    pub fn set_devices(&mut self, devices: Devices) {
        self.devices.set(devices);
    }

    /// What mods did to their sound sources since the last call, in order.
    pub fn take_playback_events(&mut self) -> Vec<PlaybackEvent> {
        self.playback.take()
    }
}
