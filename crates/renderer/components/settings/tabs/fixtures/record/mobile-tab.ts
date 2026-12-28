// The Mobile Devices tab, with phones in every state.
import { MOBILE_CAPABILITY_VERBS, type MobileBridgeStatus, type MobilePairedDevice } from '../../../../../../../src/shared/types';
import { MOBILE_VIEW_VERBS } from '../../../../../../../src/shared/mobile-bridge/mobile-permission-levels';
import type { TabState } from './state';

export const status = (more: Partial<MobileBridgeStatus> = {}): MobileBridgeStatus => ({
  enabled: true, secureStorageAvailable: true, identityFingerprint: 'feedfacecafebeef', relayUrl: 'wss://relay.kangentic.com', pairedDeviceCount: 0,
  pairingInProgress: false, relayState: 'idle', ...more,
});
export const phone = (deviceId: string, displayName: string, more: Partial<MobilePairedDevice> = {}): MobilePairedDevice => ({
  deviceId, displayName, capabilities: [...MOBILE_CAPABILITY_VERBS], accessLevel: 'full', addedByDevRig: false, pairedAt: '2026-06-01T12:00:00.000Z',
  connectionState: 'connected', connectionStateSince: null, ...more,
});
export const PIXEL = phone('a1b2c3d4e5f60718293a4b5c6d7e8f90', 'Pixel 9');
export const VIEWER = phone('0123456789abcdef0123456789abcdef', 'Living room tablet', { capabilities: [...MOBILE_VIEW_VERBS], accessLevel: 'view', connectionState: 'offline', connectionStateSince: '2026-11-01T15:17:00.000Z' });
export const SOME = phone('fedcba9876543210fedcba9876543210', 'Old phone', { capabilities: ['read-board', 'move-task', 'read-stream'], accessLevel: 'custom', connectionState: 'idle' });
/** The bridge is on, and this is what it said. */
export const bridge = (phones: MobilePairedDevice[] = [], more: object = {}, told: Partial<MobileBridgeStatus> = {}): TabState => ({
  global: { mobileBridge: { enabled: true, ...more } }, phones: { status: status({ pairedDeviceCount: phones.length, ...told }), devices: phones },
});

export const mobileTab: [string, TabState][] = [
  ['mobile', {}],
  ['mobile', { global: { mobileBridge: { enabled: false, relayMode: 'custom', relayUrl: 'wss://relay.mock.dev/' } } }],
  // What main has not said yet.
  ['mobile', { global: { mobileBridge: { enabled: true } } }],
  ['mobile', bridge()],
  ['mobile', bridge([], { relayMode: 'local' })],
  ['mobile', bridge([], { relayMode: 'custom', relayUrl: '' })],
  ['mobile', bridge([], { relayMode: 'custom', relayUrl: 'wss://relay.mock.dev/' })],
  // Settings from before the choice existed.
  ['mobile', bridge([], { relayUrl: 'wss://relay.mock.dev/' })],
  ['mobile', bridge([], { relayMode: 'later' })],
  ['mobile', bridge([], {}, { secureStorageAvailable: false })],
  ['mobile', bridge([PIXEL, VIEWER, SOME])],
  ['mobile', bridge((['connecting', 'reconnecting', 'closed', 'offline', 'idle', 'later'] as MobilePairedDevice['connectionState'][])
    .map((connectionState, at) => phone(`${at}23456789abcdef0`, `Phone ${at}`, { connectionState, connectionStateSince: '2026-11-02T08:00:00.000Z' })))],
  ['mobile', bridge([phone('ab', 'Short key', { addedByDevRig: true, connectionStateSince: '' })])],
  // A newer version gave this one a permission and a level that this one does not know.
  ['mobile', bridge([phone('0f0f', 'From later', { capabilities: ['read-board', 'later' as never], accessLevel: 'later' as never })])],
  ['mobile', { ...bridge(), phones: { status: status(), devices: [], loading: true } }],
  ['mobile', { ...bridge(), phones: { status: status(), devices: [], pairingConfirmed: { deviceId: 'ab', displayName: 'Pixel 9' } } }],
  ['mobile', { ...bridge(), phones: { status: status(), devices: [], pairingEndedReason: 'The code ran out.' } }],
  // Without a code to scan, the digits of an earlier pairing do not show.
  ['mobile', { ...bridge(), phones: { status: status(), devices: [], pairingSas: { digits: '135790', phoneStaticPublicKeyHex: 'deadbeef' } } }],
];
