//! This computer's keys: read once the system's key store answers, and made for the first pairing.

use futures_util::FutureExt;
use kangentic_analytics_push::analytics::caught::Caught;

use super::{MobileBridge, SharedWork};
use crate::identity::{BridgeIdentity, IdentityError};
use crate::report::caught_error;

impl MobileBridge {
    /// Reads the keys, once in a run. It begins with this call, and everyone who asks waits for the same end.
    /// After a failure the next call tries again.
    pub fn when_storage_ready(&self) -> SharedWork<()> {
        if let Some(warmup) = &*self.storage_warmup.borrow() {
            return warmup.clone();
        }
        let this = self.this.clone();
        let warmup = async move {
            let Some(bridge) = this.upgrade() else { return };
            if let Err(error) = bridge.warm_secure_storage().await {
                let reports = &bridge.parts.phone_reports;
                reports.failed(&error, &[("stage", "secure_storage")]);
                tracing::warn!(%error, "[mobile-bridge] could not read secure storage");
                bridge.storage_warmup.take();
            }
        };
        let warmup = warmup.boxed_local().shared();
        self.storage_warmup.replace(Some(warmup.clone()));
        self.parts.background.spawn(Box::pin(warmup.clone()));
        warmup
    }

    async fn warm_secure_storage(&self) -> Result<(), IdentityError> {
        let is_secure = self.parts.vault.is_genuine_encryption_available().await?;
        self.is_storage_secure.set(is_secure);
        if self.identity.borrow().is_none() {
            let loaded = self.parts.identities.load().await?;
            self.identity.replace(loaded);
        }
        if self.identity.borrow().is_some() && !self.is_launch_grant_applied.replace(true) {
            self.grant_new_verbs_by_level();
        }
        self.state_changed(None);
        Ok(())
    }

    /// The keys, made now when there are none. Two who ask at the same time get the same ones.
    pub(super) async fn ensure_identity(&self) -> Result<BridgeIdentity, Caught> {
        self.when_storage_ready().await;
        if let Some(identity) = self.identity() {
            return Ok(identity);
        }
        let running = self.identity_creation.borrow().clone();
        let creation = running.unwrap_or_else(|| {
            let this = self.this.clone();
            let creation = async move {
                let Some(bridge) = this.upgrade() else {
                    return Err(Caught::named("Error", "the phone link is gone"));
                };
                let created = bridge.parts.identities.load_or_create().await;
                bridge.identity_creation.take();
                match created {
                    Ok(identity) => {
                        bridge.identity.replace(Some(identity.clone()));
                        Ok(identity)
                    }
                    Err(error) => Err(caught_error(&error, &*bridge.parts.facts)),
                }
            };
            let creation = creation.boxed_local().shared();
            self.identity_creation.replace(Some(creation.clone()));
            creation
        });
        creation.await
    }
}
