//! The phone bridge.

use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{Number, OrUnknown};

string_enum! {
    pub enum MobileCapabilityVerb {
        ReadStream = "read-stream",
        ReadBoard = "read-board",
        ReadDiff = "read-diff",
        SendUserMessage = "send-user-message",
        MoveTask = "move-task",
        AnswerPermissionPrompt = "answer-permission-prompt",
        InteractiveTerminal = "interactive-terminal",
        BoardToolRead = "board-tool-read",
        BoardToolWrite = "board-tool-write",
        RegisterPush = "register-push",
        StartSession = "start-session",
        PauseSession = "pause-session",
        CommandTerminal = "command-terminal",
        UploadAttachment = "upload-attachment",
    }
}

string_enum! {
    /// A paired phone's permission level.
    pub enum MobileAccessLevel {
        Full = "full",
        View = "view",
        Custom = "custom",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileBridgeStatus {
    pub enabled: bool,
    /// False when Electron safeStorage can't genuinely encrypt (no Linux secret store, or
    /// safeStorage disabled).
    pub secure_storage_available: bool,
    /// Hex-encoded static public key, for display/verification.
    #[serde(deserialize_with = "required")]
    pub identity_fingerprint: Option<String>,
    pub relay_url: String,
    pub paired_device_count: Number,
    pub pairing_in_progress: bool,
    /// Aggregate transport state across every paired device's live relay connection: 'connected' if
    /// any is connected, else 'connecting' if any is connecting, else 'reconnecting' if any is
    /// reconnecting, else 'closed' if any is closed, else 'idle' when there are no sessions.
    pub relay_state: MobileBridgeTransportState,
}

string_enum! {
    /// The state of one relay connection, the same words as `TransportState` in `@kangentic/protocol`.
    pub enum MobileBridgeTransportState {
        Idle = "idle",
        Connecting = "connecting",
        Connected = "connected",
        Reconnecting = "reconnecting",
        Closed = "closed",
    }
}

string_enum! {
    /// What one paired device's row reports.
    pub enum MobileDeviceConnectionState {
        Idle = "idle",
        Connecting = "connecting",
        Connected = "connected",
        Reconnecting = "reconnecting",
        Closed = "closed",
        Offline = "offline",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileStartPairingResult {
    /// The `kangentic-pair://...` URI to render as a QR code.
    pub qr_uri: String,
    /// ISO 8601.
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobilePairedDevice {
    pub device_id: String,
    pub display_name: String,
    pub capabilities: Vec<OrUnknown<MobileCapabilityVerb>>,
    /// Persisted beside the roster entry; a phone paired before levels existed reads as 'full'.
    pub access_level: OrUnknown<MobileAccessLevel>,
    /// True for the phone the mobile dev rig added from a dev build (the Dev badge).
    pub added_by_dev_rig: bool,
    /// ISO 8601.
    pub paired_at: String,
    /// Live, not persisted - this device's own connection state (transport refined by whether the
    /// phone is actually attached), not the panel-wide aggregate.
    pub connection_state: OrUnknown<MobileDeviceConnectionState>,
    /// ISO 8601, live, not persisted - when `connectionState` last changed, so a row can say
    /// "Offline since 3:17 PM" rather than only "Offline".
    #[serde(deserialize_with = "required")]
    pub connection_state_since: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobilePairingSasPayload {
    /// 6-digit short authentication string for the user to compare against the phone's screen.
    pub digits: String,
    /// Hex-encoded, for display only. The roster entry itself is signed and persisted main-side.
    pub phone_static_public_key_hex: String,
}

/// Fired once the phone's sealed confirm frame opens and the device is auto-enrolled. What that frame does
/// and does not prove is in `pairing/confirm.ts` of `@kangentic/protocol`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobilePairingConfirmedPayload {
    pub device_id: String,
    /// The phone-supplied device name from the pairing handshake, not user-entered - renaming
    /// afterward is a separate action (mobile:renameDevice).
    pub display_name: String,
}

string_enum! {
    pub enum MobilePairingEndedPayloadKind {
        Cancelled = "cancelled",
        Failed = "failed",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MobilePairingEndedPayload {
    pub reason: String,
    /// 'cancelled' is a deliberate user action (Cancel, or the panel closing mid-ceremony) -
    /// already obvious from the UI transition back to idle, so the desktop does not surface its
    /// reason as a message.
    pub kind: MobilePairingEndedPayloadKind,
}

/// The longest name a paired phone keeps, in UTF-16 units.
pub const MAX_DEVICE_NAME_LENGTH: usize = 64;
