import { browserCrashKind } from '../../../../../src/shared/browser/browser-crash';
import * as owners from '../../../../../src/shared/browser/browser-owner';
import {
  GUEST_INTERCEPTED_BROWSER_SHORTCUTS,
  guestShortcutFor,
  type GuestKeyInput,
} from '../../../../../src/shared/browser/browser-pane-guest-shortcuts';
import * as partitions from '../../../../../src/shared/browser/browser-partition';
import * as urls from '../../../../../src/shared/browser/external-url';
import * as zoom from '../../../../../src/shared/browser/zoom-steps';
import { effectiveCombo } from '../../../../../src/shared/keybindings/keybindings';
import { keyStateMatchesCombo } from '../../../../../src/shared/keybindings/keyboard-combo-match';
import { constant, each, pairs } from './helpers';

const projectId = '3F2504E0-4F89-11D3-9A0C-0305E82C3301';
const taskId = 'a1b2c3d4-0000-4000-8000-000000000001';
const hex = '3f2504e04f8911d39a0c0305e82c3301';
const ownerKeys = [
  '', taskId, 'design-agent::', `design-agent::${taskId}`, 'command-terminal::', `command-terminal::${projectId}::slot-1`,
  'command-terminal::p::', 'command-terminal::::slot-1', 'command-terminal::p', 'command-terminal::a:::b', 'command-terminal::a::b::c', 'command-terminal:p::s',
  'command-terminal::a:::', 'command-terminal:::::b', 'Design-agent::x', 'command-terminal::é::🚀',
];

const key = (changes: Partial<GuestKeyInput>): GuestKeyInput => ({
  type: 'keyDown', key: 'M', code: 'KeyM', control: false, meta: false, shift: false, alt: false, ...changes,
});
const modifiers = [false, true];
const keyInputs = [
  ...modifiers.flatMap((control) => modifiers.flatMap((meta) => modifiers.flatMap((shift) => modifiers.map((alt) => key({ control, meta, shift, alt }))))),
  ...['c', 'C', 'm', 'i'].flatMap((letter) => [key({ key: letter, code: `Key${letter.toUpperCase()}`, control: true, shift: true }), key({ key: letter, code: `Key${letter.toUpperCase()}`, meta: true, shift: true })]),
  key({ type: 'keyUp', control: true, shift: true }),
  key({ type: 'char', control: true, shift: true }),
  key({ control: true, shift: true, isComposing: true }),
  key({ control: true, shift: true, isComposing: false }),
  key({ key: 'C', code: 'KeyC', control: true, meta: true, shift: true }),
];

export default {
  'browser-crash-kind': { call: browserCrashKind, inputs: each(['oom', 'memory-eviction', 'crashed', 'killed', 'OOM', '', null, undefined]) },

  'browser-owner': {
    call: (ownerKey: string) => ({
      kind: owners.browserOwnerKind(ownerKey),
      isDesignAgent: owners.isDesignAgentBrowserOwner(ownerKey),
      designAgent: owners.parseDesignAgentBrowserOwner(ownerKey),
      isCommandTerminal: owners.isCommandTerminalBrowserOwner(ownerKey),
      commandTerminal: owners.parseCommandTerminalBrowserOwner(ownerKey),
    }),
    inputs: each(ownerKeys),
  },
  'browser-owner-keys': {
    call: (first: string, second: string) => [owners.designAgentBrowserOwner(first), owners.commandTerminalBrowserOwner(first, second)],
    inputs: [[taskId, 'slot-1'], ['', '']],
  },

  // The answers of the two functions another task ports go in as arguments: the shortcut's keys, and whether they match.
  'guest-shortcut-for': {
    call: (input: GuestKeyInput, platform: string, _combo: string, _matches: boolean) => guestShortcutFor(input, platform),
    inputs: pairs(keyInputs, ['darwin', 'win32', 'linux']).map(([input, platform]): [GuestKeyInput, string, string, boolean] => {
      const combo = effectiveCombo(GUEST_INTERCEPTED_BROWSER_SHORTCUTS[0]);
      const state = { key: input.key, code: input.code, ctrlKey: input.control, metaKey: input.meta, altKey: input.alt, shiftKey: input.shift };
      return [input, platform, combo, keyStateMatchesCombo(state, combo, platform === 'darwin')];
    }),
  },
  'guest-shortcuts': constant(GUEST_INTERCEPTED_BROWSER_SHORTCUTS),

  'browser-partitions': {
    call: (project: string | null | undefined, owner: string | null | undefined) => [
      partitions.browserPartitionForTask(project, owner),
      partitions.browserPartitionForCommandTerminals(project),
      partitions.browserPartitionForOwner(project, owner),
      partitions.browserPartitionForProjectIdentity(project),
    ],
    inputs: pairs([projectId, '', null, undefined], [...ownerKeys, null, undefined]),
  },
  'browser-partition-constants': constant([partitions.BROWSER_PARTITION, partitions.LEGACY_BROWSER_PARTITION_DIR_NAME]),
  'partition-dir-name': { call: partitions.partitionDirName, inputs: each(['', 'persist:', 'persist:kangentic-browser', 'kangentic-browser', 'persist:persist:a']) },
  'parse-kng-partition-dir': {
    call: (name: string) => [partitions.parseKngPartitionDir(name), partitions.isKngPartitionDirName(name), partitions.isLegacyWorktreeJarDirName(name)],
    inputs: each([
      '', 'kng-', `kng-${hex}-${hex}`, `kng-${hex}-identity`, `kng-${hex}-terminals`, `kng-${hex}`, `kng-${hex}-`, `kng-${hex.toUpperCase()}-identity`, `kng-${hex}-${hex}0`,
      `kng-${hex}-${hex}\n`, `kng-${hex.slice(1)}-identity`, `kng-${hex}-Identity`, `x-kng-${hex}-identity`, 'kngbrowser-0a1b2c3d', 'kngbrowser-0a1b2c3', 'kngbrowser-0A1B2C3D', 'kngbrowser-0a1b2c3d4',
      `kng-${hex}-${'g'.repeat(32)}`, 'kangentic-browser',
    ]),
  },

  'url-schemes': constant([urls.TERMINAL_LINK_SCHEMES, urls.EXTERNAL_OPEN_SCHEMES, urls.EMBEDDED_BROWSER_SCHEMES]),
  'is-allowed-external-url': {
    call: urls.isAllowedExternalUrl,
    inputs: pairs(
      ['', ' ', 'https://example.com', 'HTTPS://EXAMPLE.com', ' https://example.com ', 'http://localhost:5173/a?b#c', 'https://', 'http:', 'https:example.com', 'http:/a', 'mailto:dev@example.com', 'mailto:',
        'javascript:alert(1)', 'file:///etc/passwd', 'C:\\repo', '/repo', 'example.com', '//example.com', 'https://exa mple.com', 'https://例え.jp/ä', 'ht\ntps://example.com', 'https://[::1]:80', 'https://[::1', 'http://a:99999',
        'data:text/html,x', 'ms-settings:', 'https://user:pw@example.com', 'http://1.2.3.4.5', 'http://256.1.1.1'],
      [urls.TERMINAL_LINK_SCHEMES, urls.EXTERNAL_OPEN_SCHEMES, []],
    ),
  },

  'zoom-constants': constant([zoom.ZOOM_STEPS, zoom.MIN_ZOOM, zoom.MAX_ZOOM, zoom.WHEEL_ZOOM_STEP]),
  'zoom-steps': {
    call: (current: number) => [zoom.wheelZoomTarget(current, 'in'), zoom.wheelZoomTarget(current, 'out'), zoom.stepZoom(current, 1), zoom.stepZoom(current, -1)],
    inputs: each([0, 0.1, 0.25, 0.29, 0.33, 0.6, 0.7, 0.85, 1, 1.05, 1.2, 1.375, 1.6, 2.25, 3.5, 4.5, 4.9, 5, 10, -1]),
  },
};
