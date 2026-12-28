import type { MobileAccessLevel, MobileBridgeStatus, MobileBridgeTransportState, MobileCapabilityVerb, MobileDeviceConnectionState, MobilePairedDevice, MobilePairingConfirmedPayload, MobilePairingEndedPayload, MobilePairingSasPayload, MobileStartPairingResult } from '../../../../../src/shared/types';

export const samples = {
  MobileBridgeStatus: [
    { enabled: true, secureStorageAvailable: true, identityFingerprint: 'text 6', relayUrl: 'text 7', pairedDeviceCount: 1.5, pairingInProgress: true, relayState: 'closed' },
    { enabled: false, secureStorageAvailable: false, identityFingerprint: null, relayUrl: 'text 8', pairedDeviceCount: 0, pairingInProgress: false, relayState: 'idle' },
  ] satisfies MobileBridgeStatus[],
  MobileStartPairingResult: [
    { qrUri: 'text 9', expiresAt: 'text 0' },
    { qrUri: 'text 1', expiresAt: 'text 2' },
  ] satisfies MobileStartPairingResult[],
  MobilePairedDevice: [
    { deviceId: 'text 3', displayName: 'text 4', capabilities: ['upload-attachment'], accessLevel: 'custom', addedByDevRig: true, pairedAt: 'text 5', connectionState: 'offline', connectionStateSince: 'text 6' },
    { deviceId: 'text 7', displayName: 'text 8', capabilities: [], accessLevel: 'full', addedByDevRig: false, pairedAt: 'text 9', connectionState: 'idle', connectionStateSince: null },
  ] satisfies MobilePairedDevice[],
  MobilePairingSasPayload: [
    { digits: 'text 0', phoneStaticPublicKeyHex: 'text 1' },
    { digits: 'text 2', phoneStaticPublicKeyHex: 'text 3' },
  ] satisfies MobilePairingSasPayload[],
  MobilePairingConfirmedPayload: [
    { deviceId: 'text 4', displayName: 'text 5' },
    { deviceId: 'text 6', displayName: 'text 7' },
  ] satisfies MobilePairingConfirmedPayload[],
  MobilePairingEndedPayload: [
    { reason: 'text 8', kind: 'failed' },
    { reason: 'text 9', kind: 'cancelled' },
  ] satisfies MobilePairingEndedPayload[],
};

export const values = {
  MobileCapabilityVerb: Object.keys({ 'read-stream': true, 'read-board': true, 'read-diff': true, 'send-user-message': true, 'move-task': true, 'answer-permission-prompt': true, 'interactive-terminal': true, 'board-tool-read': true, 'board-tool-write': true, 'register-push': true, 'start-session': true, 'pause-session': true, 'command-terminal': true, 'upload-attachment': true } satisfies Record<MobileCapabilityVerb, true>),
  MobileAccessLevel: Object.keys({ full: true, view: true, custom: true } satisfies Record<MobileAccessLevel, true>),
  MobileBridgeTransportState: Object.keys({ idle: true, connecting: true, connected: true, reconnecting: true, closed: true } satisfies Record<MobileBridgeTransportState, true>),
  MobileDeviceConnectionState: Object.keys({ idle: true, connecting: true, connected: true, reconnecting: true, closed: true, offline: true } satisfies Record<MobileDeviceConnectionState, true>),
  MobilePairingEndedPayloadKind: Object.keys({ cancelled: true, failed: true } satisfies Record<NonNullable<MobilePairingEndedPayload['kind']>, true>),
};
