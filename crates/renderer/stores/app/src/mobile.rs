//! The phones paired with this computer: `mobile-store.ts`.

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    MobileBridgeStatus, MobileCapabilityVerb, MobilePairedDevice, MobilePairingConfirmedPayload,
    MobilePairingSasPayload, MobileStartPairingResult,
};

use crate::handle::{Latest, both, handle, state};
use crate::window::{Answer, Window};
use crate::{Running, Shared};

/// What pairing a phone needs besides [`Window`]. The names are those of `mobile` in the original.
pub trait MobileWindow: Window {
    /// `mobile.getStatus`
    fn mobile_status(&self) -> Answer<MobileBridgeStatus>;
    /// `mobile.listDevices`
    fn mobile_devices(&self) -> Answer<Vec<MobilePairedDevice>>;
    /// `mobile.startPairing`
    fn start_mobile_pairing(&self) -> Answer<MobileStartPairingResult>;
    /// `mobile.cancelPairing`
    fn cancel_mobile_pairing(&self) -> Answer<()>;
    /// `mobile.revokeDevice`
    fn revoke_mobile_device(&self, device_id: &str) -> Answer<()>;
    /// `mobile.renameDevice`
    fn rename_mobile_device(&self, device_id: &str, display_name: &str) -> Answer<()>;
    /// `mobile.setDeviceCapabilities`
    fn set_mobile_device_capabilities(
        &self,
        device_id: &str,
        capabilities: &[MobileCapabilityVerb],
    ) -> Answer<()>;
}

state! {
    /// The bridge to the phones, the paired ones, and the pairing under way.
    MobileState,
    /// The parts of [`MobileState`].
    MobileField {
        status: Option<Shared<MobileBridgeStatus>> = Status "status",
        devices: Shared<Vec<MobilePairedDevice>> = Devices "devices",
        loading: bool = Loading "loading",
        /// The digits both screens show, for the person to compare.
        pairing_sas: Option<Shared<MobilePairingSasPayload>> = PairingSas "pairingSas",
        pairing_confirmed: Option<Shared<MobilePairingConfirmedPayload>> = PairingConfirmed "pairingConfirmed",
        pairing_ended_reason: Option<String> = PairingEndedReason "pairingEndedReason",
    }
}

impl MobileState {
    pub fn set_pairing_sas(&mut self, payload: MobilePairingSasPayload) {
        self.pairing_sas = Some(payload.into());
    }

    pub fn clear_pairing_sas(&mut self) {
        self.pairing_sas = None;
    }

    pub fn set_pairing_confirmed(&mut self, payload: MobilePairingConfirmedPayload) {
        self.pairing_sas = None;
        self.pairing_confirmed = Some(payload.into());
    }

    pub fn clear_pairing_confirmed(&mut self) {
        self.pairing_confirmed = None;
    }

    pub fn set_pairing_ended(&mut self, reason: String) {
        self.pairing_ended_reason = Some(reason);
    }

    pub fn clear_pairing_ended(&mut self) {
        self.pairing_ended_reason = None;
    }
}

/// The last request for each list. Two can be under way, and only the newer one's answer counts.
#[derive(Default)]
struct Requests {
    status: Latest,
    devices: Latest,
}

handle! {
    /// The paired phones, and what can be done with them.
    Mobile: MobileState, MobileField, MobileWindow, Requests
}

impl Mobile {
    pub fn load_status(&self) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let request = this.0.memory.status.next();
            let status = this.window().mobile_status().await?;
            if this.0.memory.status.is(request) {
                this.set(|state| state.status = Some(status.into()));
            }
            Ok(())
        })
    }

    pub fn load_devices(&self) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let request = this.0.memory.devices.next();
            let devices = this.window().mobile_devices().await?;
            if this.0.memory.devices.is(request) {
                this.set(|state| state.devices = devices.into());
            }
            Ok(())
        })
    }

    pub fn start_pairing(&self) -> Running<Result<MobileStartPairingResult, CaughtError>> {
        let this = self.clone();
        self.start(async move {
            this.set(|state| {
                state.loading = true;
                state.pairing_sas = None;
                state.pairing_confirmed = None;
                state.pairing_ended_reason = None;
            });
            let started = async {
                let pairing = this.window().start_mobile_pairing().await?;
                this.load_status().await?;
                Ok(pairing)
            }
            .await;
            this.set(|state| state.loading = false);
            started
        })
    }

    pub fn cancel_pairing(&self) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            this.window().cancel_mobile_pairing().await?;
            this.set(MobileState::clear_pairing_sas);
            this.load_status().await
        })
    }

    pub fn revoke_device(&self, device_id: &str) -> Running<Result<(), CaughtError>> {
        let (this, revoked) = (self.clone(), self.window().revoke_mobile_device(device_id));
        self.start(async move {
            revoked.await?;
            both(this.load_devices(), this.load_status()).await?;
            Ok(())
        })
    }

    pub fn rename_device(
        &self,
        device_id: &str,
        display_name: &str,
    ) -> Running<Result<(), CaughtError>> {
        self.then_load_devices(self.window().rename_mobile_device(device_id, display_name))
    }

    pub fn set_device_capabilities(
        &self,
        device_id: &str,
        capabilities: &[MobileCapabilityVerb],
    ) -> Running<Result<(), CaughtError>> {
        self.then_load_devices(
            self.window()
                .set_mobile_device_capabilities(device_id, capabilities),
        )
    }

    fn then_load_devices(&self, changed: Answer<()>) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            changed.await?;
            this.load_devices().await
        })
    }
}
