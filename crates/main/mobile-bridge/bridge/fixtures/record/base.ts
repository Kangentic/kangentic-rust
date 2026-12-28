// The list of paired phones, and the answers read off a screen.
import { bytesToHex, ed25519Sign, hexToBytes, signRosterEntry, type CapabilityVerb } from '../../../../../../packages/protocol/src/index';
import { ed25519 } from '@noble/curves/ed25519.js';
import { PATHS } from '../../../../../../src/main/config/paths';
import type { BridgeIdentity } from '../../../../../../src/main/mobile-bridge/identity';
import { mobileBridgeReporter } from '../../../../../../src/main/mobile-bridge/mobile-bridge-report';
import { extractNumberedOptions, extractPromptOptions } from '../../../../../../src/main/mobile-bridge/prompt-options-probe';
import {
  addOrReplaceDevice,
  clearRoster,
  encodeAccessForSigning,
  loadRoster,
  markDevRigDevice,
  revokeDevice,
  setDeviceCapabilities,
  setDeviceDisplayName,
  type AddDeviceInput,
  type PairedDeviceRoster,
} from '../../../../../../src/main/mobile-bridge/roster-store';
import { FORCED_REDIAL_DESCRIPTIONS } from '../../../../../../src/main/mobile-bridge/session/forced-redial-reason';

type Step = [string, ...unknown[]];

// ---------------------------------------------------------------- the roster

const ROSTER = '/config/mobile-bridge-roster.json';
/** Made-up keys: every byte is the same. */
const SECRET = new Uint8Array(32).fill(7);
const OTHER_SECRET = new Uint8Array(32).fill(8);
const PHONE_KEY = '11'.repeat(32);
const OTHER_KEY = '22'.repeat(32);
const identityWith = (secretKey: Uint8Array): BridgeIdentity => ({
  staticKeyPair: { secretKey: new Uint8Array(32).fill(1), publicKey: new Uint8Array(32).fill(2) },
  masterSigningKeyPair: { secretKey, publicKey: ed25519.getPublicKey(secretKey) },
  createdAt: '2026-01-01T00:00:00.000Z',
});
const identity = identityWith(SECRET);

const shown = (roster: PairedDeviceRoster): unknown => ({
  key: bytesToHex(roster.masterSigningPublicKey),
  devices: roster.devices.map((device) => ({
    deviceId: device.deviceId,
    staticPublicKey: bytesToHex(device.staticPublicKey),
    displayName: device.displayName,
    capabilities: device.capabilities,
    pairedAt: device.pairedAt,
    expiresAt: device.expiresAt ?? null,
    accessLevel: device.accessLevel,
    addedByDevRig: device.addedByDevRig,
  })),
});

function runRoster(_files: Record<string, string>, steps: Step[]): unknown {
  PATHS.configDir = '/config';
  const failures = ((globalThis as Record<string, unknown>).portWriteFailures ??= []) as unknown[];
  failures.length = 0;
  const reports: unknown[] = [];
  mobileBridgeReporter.report = (error, options) => {
    reports.push({ name: (error as Error).name, tags: options?.tags ?? {} });
    return true;
  };
  const answers = steps.map(([what, ...values]) => {
    try {
      const [first, second, third] = values as [string, never, never];
      if (what === 'load') return shown(loadRoster(identity));
      if (what === 'add') {
        const { key, ...input } = first as unknown as Omit<AddDeviceInput, 'staticPublicKey'> & { key: string };
        return shown(addOrReplaceDevice(identity, { ...input, staticPublicKey: hexToBytes(key) }));
      }
      if (what === 'grant') return shown(setDeviceCapabilities(identity, first, second, third));
      if (what === 'rename') return shown(setDeviceDisplayName(identity, first, second));
      if (what === 'mark') return shown(markDevRigDevice(identity, first, second));
      if (what === 'revoke') return shown(revokeDevice(identity, first));
      clearRoster();
      return null;
    } catch (error) {
      return { threw: (error as Error).name, message: (error as Error).message };
    }
  });
  return { answers, reports, failures: [...failures] };
}

const add = (deviceId: string, more: Record<string, unknown> = {}): Step =>
  ['add', { deviceId, key: PHONE_KEY, displayName: 'Phone', capabilities: ['read-stream', 'read-board'], expiresAt: null, ...more }];

/** An entry as the app writes it, with what a case changes. */
function entry(changes: Record<string, unknown> = {}, access: Record<string, unknown> | null = {}, secret = SECRET): Record<string, unknown> {
  const signed = {
    deviceId: 'phone-1',
    staticPublicKey: hexToBytes(PHONE_KEY),
    displayName: 'Phone é😀',
    capabilities: ['read-stream', 'a-verb-of-tomorrow', 'read-board'] as CapabilityVerb[],
    pairedAt: '2026-01-01T00:00:00.000Z',
    expiresAt: null as string | null,
  };
  const { staticPublicKey, signature, ...rest } = signRosterEntry(secret, signed);
  const level = { accessLevel: 'view' as const, addedByDevRig: false };
  const stored = { ...rest, staticPublicKeyHex: bytesToHex(staticPublicKey), signatureHex: bytesToHex(signature) };
  const kept = {
    accessLevel: level.accessLevel,
    accessSignatureHex: bytesToHex(ed25519Sign(encodeAccessForSigning(signed.deviceId, staticPublicKey, level), secret)),
  };
  return { ...stored, ...(access === null ? {} : { ...kept, ...access }), ...changes };
}
const rigAccess = {
  addedBy: 'dev-rig',
  accessLevel: 'full',
  accessSignatureHex: bytesToHex(ed25519Sign(encodeAccessForSigning('phone-1', hexToBytes(PHONE_KEY), { accessLevel: 'full', addedByDevRig: true }), SECRET)),
};
const file = (devices: unknown, more: Record<string, unknown> = {}): Record<string, string> =>
  ({ [ROSTER]: JSON.stringify({ masterSigningPublicKeyHex: bytesToHex(identity.masterSigningKeyPair.publicKey), devices, ...more }) });
const NONE = { '/config/other.json': '{}' };
/** A folder where the file should be cannot be read, and is there. */
const UNREADABLE = { [`${ROSTER}/x`]: '' };
const LOAD: Step[] = [['load']];

const rosterInputs: Array<[Record<string, string>, Step[]]> = [
  [NONE, [['load'], ['revoke', 'phone-1'], ['clear'], ['load']]],
  [NONE, [['rename', 'ghost', 'Name'], ['grant', 'ghost', ['read-board'], 'custom'], ['mark', 'ghost', 'Name']]],
  [NONE, [add('phone-1'), add('phone-2', { key: OTHER_KEY, accessLevel: 'view', expiresAt: '2026-02-01T00:00:00.000Z' }), add('phone-1', { displayName: 'Again' }), ['load']]],
  [NONE, [add('phone-1', { addedByDevRig: true, accessLevel: 'custom' }), ['rename', 'phone-1', 'New "name"\u2028'], ['load'], ['grant', 'phone-1', ['read-board'], 'view'], ['load']]],
  [NONE, [add('phone-1'), add('phone-2', { key: OTHER_KEY }), ['mark', 'phone-1', 'Dev phone'], ['load'], ['revoke', 'phone-1'], ['load'], ['clear'], ['load']]],
  [file([entry()]), [['load'], ['rename', 'phone-1', 'Renamed'], ['load']]],
  [file([entry({}, null)]), [['load'], ['rename', 'phone-1', 'Renamed']]],
  [file([entry({}, rigAccess)]), [['load'], ['grant', 'phone-1', ['read-board'], 'custom']]],
  // Changed by hand.
  [file([entry({ displayName: 'Other' }), entry({ deviceId: 'phone-2' }), entry({ capabilities: ['move-task'] }), entry({ expiresAt: '2030-01-01' }), entry()]), LOAD],
  [file([entry({}, {}, OTHER_SECRET)]), LOAD],
  [file([entry({}, { accessLevel: 'full' })]), LOAD],
  [file([entry({}, { accessLevel: 'owner' })]), LOAD],
  [file([entry({}, { accessLevel: undefined })]), LOAD],
  [file([entry({}, { accessSignatureHex: undefined })]), LOAD],
  [file([entry({}, { accessSignatureHex: 'zz' })]), LOAD],
  [file([entry({}, { accessSignatureHex: 'ab' })]), LOAD],
  [file([entry({}, { accessSignatureHex: 5 })]), LOAD],
  [file([entry({}, { addedBy: 'dev-rig' })]), LOAD],
  [file([entry({}, { addedBy: 'somebody' })]), LOAD],
  [file([entry({}, { ...rigAccess, addedBy: undefined })]), LOAD],
  [file([entry({}, null), entry({ addedBy: 'dev-rig' }, null)]), LOAD],
  // One entry of another shape makes the whole file unreadable. Others only drop out.
  [file([entry(), entry({ signatureHex: 'zz' })]), LOAD],
  [file([entry(), entry({ signatureHex: 'abab' })]), LOAD],
  [file([entry(), entry({ signatureHex: undefined })]), LOAD],
  [file([entry(), entry({ staticPublicKeyHex: 'zz' })]), LOAD],
  [file([entry(), entry({ staticPublicKeyHex: 'abab' })]), LOAD],
  [file([entry(), entry({ capabilities: undefined })]), LOAD],
  [file([entry(), entry({ capabilities: 'read-board' })]), LOAD],
  [file([entry(), entry({ deviceId: undefined, displayName: 5, pairedAt: null })]), LOAD],
  [file([entry(), null]), LOAD],
  [file({}), LOAD],
  [file([], { masterSigningPublicKeyHex: undefined }), LOAD],
  [file([entry()], { masterSigningPublicKeyHex: 'abab' }), LOAD],
  [file([entry()], { masterSigningPublicKeyHex: bytesToHex(ed25519.getPublicKey(OTHER_SECRET)) }), [['load'], add('phone-2')]],
  ...['', 'null', '[]', '{not json', '\uFEFF{}'].map((text): [Record<string, string>, Step[]] => [{ [ROSTER]: text }, [['load'], add('phone-1'), ['load']]]),
  // The file is there and cannot be read, so nothing is written over it.
  [UNREADABLE, [['load'], add('phone-1'), ['rename', 'phone-1', 'Name'], ['grant', 'phone-1', ['read-board'], 'view'], ['mark', 'phone-1', 'Dev phone'], ['revoke', 'phone-1']]],
];

// ---------------------------------------------------------------- the answers on a screen

const dialog = (...rows: string[]): string => ['\x1b]0;Agent\x07', 'Working on it\r\n', '\r\n', ...rows.map((row) => `\x1b[38;5;180m${row}\x1b[0m\r\n`), '\r\n'].join('');
const PERMISSION = [
  '╭──────────────────────────────────────────────────────────╮',
  '│ Bash command                                             │',
  '│   npm install left-pad                                   │',
  '│ Do you want to proceed?                                  │',
  '│ ❯ 1. Yes                                                 │',
  "│   2. Yes, and don't ask again for this command           │",
  '│   3. No, and tell the agent what to do differently       │',
  '╰──────────────────────────────────────────────────────────╯',
];
const rows = (count: number): string[] => Array.from({ length: count }, (_, index) => `row ${index}`);

const recordings = {
  roster: { call: runRoster, now: '2026-03-04T05:06:07.089Z', files: (files: Record<string, string>) => files, inputs: rosterInputs },
  'numbered-options': {
    call: extractNumberedOptions,
    inputs: [
      [''], ['1. One'], ['1. One\n2. Two'], ['2. Two\n3. Three'], ['1. One\n3. Three'], ['1. One\n2. Two\n4. Four'],
      ['│ ❯ 1. Approve   │\n│   2. Deny      │'], ['┃ ❯1. Approve ┃\n┃ 2. Deny'], ['│││ 1. A │││\n│ 2. B │'], ['❯ ❯ 1. A\n2. B'],
      ['1. Old\n2. Older\n1. New\n2. Newer\n3. Newest'], ['Plan:\n1. Add\n2. Wire\n3. Ship\n\nProceed?\n❯ 1. Yes\n  2. No'],
      // An answer that wrapped.
      ['1. Yes\n2. Yes, and\n   more\n3. No'], ['1. A\n2. B\n\nProceed?\n1. Yes, and\n   more\n2. No'], ['1. A\n\n2. B'], ['1. A\n\n2. B\n1. C\n2. D'],
      [['1. A', '2. B', ...rows(11)].join('\n')], [['1. A', '2. B', ...rows(12)].join('\n')], [['1. A', '2. B', ...rows(13)].join('\n')], [['1. A', '2. B', ...rows(12), '', '  ', ''].join('\n')],
      ['1.One\n2.Two'], ['1. \n2. '], ['1.  Wide \n2.\tTab'], ['01. A\n2. B'], ['1) A\n2) B'], ['٣. A\n2. B'], ['1. A\r\n2. B\r'], ['1. A\u2028x\n2. B'], ['1.\u00A0A\n2.\uFEFFB'], ['1.\u0085A\n2.\u0085B'],
      ['99999999999999999999999. A\n1. B\n2. C'], ['1. ❯\n2. │'], ['x 1. A\n2. B'],
    ].map((input) => input as [string]),
  },
  'prompt-options': {
    call: extractPromptOptions,
    inputs: [
      [''], ['   '], [dialog(...PERMISSION)], [dialog(...PERMISSION), { cols: 80, rows: 24 }], [dialog(...PERMISSION), { cols: 30, rows: 24 }],
      [`${rows(120).join('\r\n')}\r\n${dialog(...PERMISSION)}`, { cols: 80, rows: 24 }], [`${rows(120).join('\r\n')}\r\n${dialog(...PERMISSION)}`],
      ['Compiling\r\n\x1b[32m✓\x1b[0m done\r\n'],
      // Each row fills the screen, so the next begins by wrapping. An emoji is two columns wide.
      [['All checks ✅ ✅ ✅ ready?'.padEnd(37), '❯ 1. Yes'.padEnd(40), '  2. No'.padEnd(40)].join(''), { cols: 40, rows: 10 }],
    ] as Array<[string, { cols: number; rows: number }?]>,
  },
  'forced-redial-descriptions': { call: () => FORCED_REDIAL_DESCRIPTIONS, inputs: [[]] },
};

export default recordings;
