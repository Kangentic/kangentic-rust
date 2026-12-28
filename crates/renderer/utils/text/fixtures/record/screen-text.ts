// The helpers that only work something out: which words, which color, which row.
//
// worktree-placement.tsx is not here. It uses Lingui's build-time macros, which this recorder's bundler
// cannot expand, so its Rust test has the cases of tests/unit/worktree-placement.test.ts.
import { electronAPI } from './page';
import { callHook } from './terminal-state';
import { i18n } from '@lingui/core';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { endsOwnCallTurn, resolveIdleToast } from '../../../../../../src/renderer/utils/idle-toast';
import { motionReduced } from '../../../../../../src/renderer/utils/motion-reduced';
import { nextProjectToOpen } from '../../../../../../src/renderer/utils/next-project';
import { derivePanelSessions } from '../../../../../../src/renderer/utils/panel-sessions';
import { resolveEffortDisplay, resolveModelDisplay } from '../../../../../../src/renderer/utils/pill-provenance';
import { getProgressColor } from '../../../../../../src/renderer/utils/progress-color';
import { PUSH_TO_TALK_ACTION_ID, pushToTalkMouseButtons, usePushToTalkCombo } from '../../../../../../src/renderer/utils/push-to-talk-buttons';
import * as rateLimit from '../../../../../../src/renderer/utils/rate-limit-window';
import { prefersDarkText, readableTextOn } from '../../../../../../src/renderer/utils/readable-text';
import { slideOffsets } from '../../../../../../src/renderer/utils/run-order-slide';
import { sendToBacklogAsksFirst } from '../../../../../../src/renderer/utils/send-to-backlog-confirm';
import { sessionToggleRowFor } from '../../../../../../src/renderer/utils/session-toggle';
import { shellDisplayName } from '../../../../../../src/renderer/utils/shell-display-name';
import { slugify } from '../../../../../../src/renderer/utils/slugify';
import { offersAutomationsSwitch } from '../../../../../../src/renderer/utils/task-automations';
import { SHORTCUT_TEMPLATE_VARS, resolveShortcutCommand } from '../../../../../../src/renderer/utils/template-vars';
import { randomTexts, seeded } from './random';

const { below, pick } = seeded(52);
const times = <Item>(count: number, make: () => Item) => Array.from({ length: count }, make);
const flip = () => below(2) === 1;
/** Every way to pick one value from each list. */
const everyWay = (...lists: readonly unknown[][]): unknown[][] =>
  lists.reduce<unknown[][]>((ways, list) => ways.flatMap((way) => list.map((value) => [...way, value])), [[]]);

const activities = ['thinking', 'idle', 'permission'];
const reasons = [
  null,
  { kind: 'turn-active' },
  { kind: 'tool', pendingCount: 1, currentTool: null },
  { kind: 'idle', since: 1 },
  { kind: 'idle', since: 1, inOwnCall: true },
  { kind: 'idle', since: 1, inOwnCall: false },
  { kind: 'permission', since: 1 },
  { kind: 'permission', since: 1, waitKind: 'question' },
  { kind: 'permission', since: 1, waitKind: 'approval' },
];
const toastInput = (state: unknown, previousState: unknown, reason: unknown, taskTitle: unknown) => ({
  state, previousState, reason, taskTitle, enabled: true, isCurrentProject: true, transient: false,
  ownedByDetailSurface: false, sessionIdShort: 'abc12345', endsOwnCall: false, inRunningWorkflow: false,
});
const quiet = [{ enabled: false }, { isCurrentProject: false }, { transient: true }, { ownedByDetailSurface: true }, { endsOwnCall: true }, { inRunningWorkflow: true }];

const rateWindow = () => ({
  id: pick(['5h', '7d', 'opus']), label: '5h session', iconKind: 'session', usedPercentage: below(101),
  resetsAt: pick([0, 800, 900, 940, 960, 961, 1000, 1060, 1061, 2000]),
  ...(flip() ? { agent: pick(['claude', 'codex']) } : {}),
  ...(flip() ? { accountId: pick(['one', 'two']) } : {}),
  ...(flip() ? { windowDurationSeconds: pick([3600, 18000, 604800]) } : {}),
  ...(flip() ? { generation: below(3) } : {}),
});
const windows = (most = 7) => times(below(most), rateWindow);
const snapshot = (name: string) => ({ rateLimits: windows(), capturedAt: 1000 + below(1000), sourceSessionId: name });
const shape = (id: string) => ({ id, label: id, iconKind: 'session', windowDurationSeconds: 3600 });
const agents = [null, '', 'claude', 'codex', 'aider'];
const accounts = [null, '', 'one', 'two', 'three'];

const order = () => ['a', 'b', 'c', 'd', 'e', 'f'].filter(() => below(4) > 0).sort(() => below(3) - 1);

const shells = [
  null, '', 'C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe', 'C:/Program Files/PowerShell/7/pwsh.exe', 'pwsh', 'CMD.EXE',
  'C:\\Program Files\\Git\\bin\\bash.exe', '/bin/bash', 'bash', '/usr/bin/zsh', '/usr/bin/fish', '/usr/bin/nu', 'nu.exe', '/bin/dash', '/bin/ksh', '/bin/sh',
  'wsl -d Ubuntu', 'WSL  -D  Ubuntu 24.04 ', 'wSl\t-d\tDebian', 'wsl -d', 'wsl -d ', 'wsl.exe -d Ubuntu', 'w l -d Ubuntu', 'wsl -x Ubuntu', 'wsl -d Two\nLines',
  '/opt/elvish', 'C:\\shells\\', '.exe', 'a.exe.exe', 'xonsh.EXE', '/bin/Straße', '/bin/ÉCOLE',
];

const template = (): string => pick(['{{cwd}}', '{{branchName}}', '{{taskTitle}}', '{{projectPath}}', '{{ cwd }}', 'echo ', '"', ' && ', '{', '}}', '$&', 'é', '\n']);
const value = (): string => pick(['a', '/home/dev/x', 'C:\\Users\\dev', '$', '$$', '$&', "$'", '$`', '$1', '$<x>', '`', '"', ';', '|', '{{taskTitle}}', '{{projectPath}}', ' ', '😀']);
const values = (length: number) => times(below(length), value).join('');

function combo(hotkeyOverrides: Record<string, string> | null): string {
  const before = useConfigStore.getState().globalConfig;
  useConfigStore.setState({ globalConfig: { ...before, hotkeyOverrides: hotkeyOverrides ?? undefined } } as never);
  try {
    return callHook(usePushToTalkCombo);
  } finally {
    useConfigStore.setState({ globalConfig: before });
  }
}

function shellName(shellPath: string | null, onHost: boolean, platform: string): string {
  const before = electronAPI.platform;
  electronAPI.platform = platform;
  try {
    return shellDisplayName(shellPath, { onHost });
  } finally {
    electronAPI.platform = before;
  }
}

function motion(hasClass: boolean, prefersReduced: boolean): boolean {
  const page = globalThis as unknown as Record<string, unknown>;
  const { matchMedia } = page;
  page.document = { documentElement: { classList: { contains: (name: string) => hasClass && name === 'no-motion' } } };
  page.matchMedia = (query: string) => ({ matches: prefersReduced && query === '(prefers-reduced-motion: reduce)' });
  try {
    return motionReduced();
  } finally {
    delete page.document;
    page.matchMedia = matchMedia;
  }
}

const pills = [null, '', 'low', 'high'];
const optional = [null, '', 'x'];

export default {
  'idle-toast': {
    call: (input: unknown) => resolveIdleToast(input as Parameters<typeof resolveIdleToast>[0]),
    inputs: [
      ...everyWay(activities, [undefined, ...activities], reasons, [undefined, 'Fix <0/> {it}']).map(([state, previous, reason, title]) => toastInput(state, previous, reason, title)),
      ...everyWay(['idle', 'permission'], quiet).map(([state, change]) => ({ ...toastInput(state, 'thinking', null, 'Fix it'), ...(change as object) })),
    ].map((input) => [input]),
  },
  'ends-own-call-turn': { call: (reason: unknown) => endsOwnCallTurn(reason as never), inputs: reasons.map((reason) => [reason]) },
  'motion-reduced': { call: motion, inputs: everyWay([false, true], [false, true]) },
  'next-project': {
    call: (projects: unknown, gone: string | null) => nextProjectToOpen(projects as never, gone)?.id ?? null,
    inputs: times(80, () => [
      ['a', 'b', 'c', 'd'].slice(0, below(5)).map((id) => ({ id, last_opened: pick(['', '2026-01-01', '2026-01-02', '\u{1f600}', '\uffee']) })),
      pick([null, 'a', 'b']),
    ]),
  },
  'panel-sessions': {
    call: (input: Parameters<typeof derivePanelSessions>[0]) => {
      const { active, owned, visible } = derivePanelSessions(input);
      return { active: active.map(({ id }) => id), owned: [...owned], visible: visible.map(({ id }) => id) };
    },
    inputs: times(100, () => [{
      sessions: ['s1', 's2', 's3', 's4', 's5'].slice(0, below(6)).map((id) => ({
        id, taskId: pick(['t1', 't2', 't3']), projectId: pick(['p', 'p', 'q']), status: pick(['running', 'running', 'queued', 'exited', 'suspended']),
        ...(below(3) === 0 ? { transient: flip() } : {}),
      })),
      currentProjectId: pick(['p', 'p', 'q', null]),
      dialogSessionIds: ['s1', 's2', 'gone'].filter(flip),
      remoteDetailTaskIds: ['t1', 't3'].filter(flip),
      mobileTerminalStreamedSessionIds: ['s4', 's2'].filter(flip),
    }]),
  },
  'pill-effort': {
    call: (live: string | null, task: string | null, lane: string | null, project: string | null) => resolveEffortDisplay({
      liveEffort: live, taskEffortOverride: task, swimlaneEffortOverride: lane, projectDefaultEffort: project,
    }),
    inputs: everyWay(pills, pills, pills, [null, 'medium']),
  },
  'pill-model': {
    call: (live: string | null, task: string | null, lane: string | null, project: string | null, landed: boolean) => resolveModelDisplay({
      liveModelName: live, telemetryLanded: landed, taskModelOverride: task, swimlaneModelOverride: lane, projectDefaultModel: project,
    }),
    inputs: [...everyWay(optional, optional, optional, [null, ''], [false, true]), [null, null, null, 'opus', false], [null, 'a', 'b', null, false], [null, null, 'b', 'opus', false]],
  },
  'progress-color': { call: getProgressColor, inputs: [-1, 0, 69.9, 70, 89.99, 90, 100, 250].map((percentage) => [percentage]) },
  'push-to-talk-buttons': {
    call: (enabled: boolean, keys: string) => [...pushToTalkMouseButtons({ enabled, combo: keys })],
    inputs: everyWay([true, false], ['', 'Mouse:Back', 'Mouse:Forward', 'Mouse:Forward+Mouse:Back', 'Ctrl+Mouse:Back', 'Mod+Shift+Space', 'Mouse:Middle']),
  },
  'push-to-talk-combo': {
    call: combo,
    inputs: [null, {}, { [PUSH_TO_TALK_ACTION_ID]: '' }, { [PUSH_TO_TALK_ACTION_ID]: 'Mouse:Back' }, { 'board.search': 'Mod+K' }].map((overrides) => [overrides]),
  },
  'rate-limit-label': {
    call: rateLimit.rateLimitWindowLabel,
    inputs: ['7d weekly', 'Plan credits', 'Usage', '5h session', '30m session', '5d session', '14d', '7d', 'd', '٣d', '5h session\n', 'Opus weekly', '', '05h session'].map((label) => [label]),
  },
  'rate-limit-live': { call: rateLimit.liveRateLimitWindows, inputs: times(60, () => [windows(), pick([0, 900_000, 1_000_000, 1_000_001])]) },
  'rate-limit-agent': { call: rateLimit.rateLimitWindowsForAgent, inputs: times(80, () => [windows(), pick(agents)]) },
  'rate-limit-account': { call: rateLimit.rateLimitWindowsForAccount, inputs: times(200, () => [windows(9), pick(accounts)]) },
  'rate-limit-session-agent': { call: (own: never, fallback: string | null) => rateLimit.sessionRateLimitAgent(own ?? undefined, fallback), inputs: times(40, () => [pick([null, windows(4)]), pick(agents)]) },
  'rate-limit-shortest-first': { call: rateLimit.rateLimitWindowsShortestFirst, inputs: times(60, () => [windows(9)]) },
  'rate-limit-merge': {
    call: rateLimit.mergeRateLimitSnapshot,
    inputs: times(400, () => [pick([null, snapshot('old'), snapshot('old'), snapshot('old')]), snapshot('new'), pick([0, 900_000, 950_000])]),
  },
  'rate-limit-elapsed': {
    call: rateLimit.windowElapsedPercentage,
    inputs: everyWay([0, -5, 1000, 4600, 18000.5], [0, -1, 3600, 18000], [0, 900_000, 1_000_000, 4_000_000, 4_600_000, 9_000_000]),
  },
  'rate-limit-lines': {
    call: rateLimit.accountUsageLines,
    inputs: times(200, () => [['5h', '7d', 'opus'].filter(flip).map(shape), windows(5), below(4) > 0, ['5h', 'opus'].filter(flip)]),
  },
  'readable-text': {
    call: (color: string) => ({ dark: prefersDarkText(color), text: readableTextOn(color) }),
    inputs: [
      '', '#', '#fff', '000', ' #AbC ', '#12345', '#1234567', '##fff', 'red', '#ggg', '#ffé', '\ufeff#000\ufeff', '\u0085#000',
      ...times(300, () => `#${below(0x1000000).toString(16).padStart(6, '0')}`),
      ...times(60, () => `#${below(0x1000).toString(16).padStart(3, '0')}`),
      // The grays around the place where the answer changes.
      ...Array.from({ length: 40 }, (_unused, step) => `#${(100 + step).toString(16).repeat(3)}`),
    ].map((color) => [color]),
  },
  'run-order-slide': {
    call: (before: string[], after: string[], heights: Record<string, number | null>, gap: number) => slideOffsets(before, after, (id) => heights[id] ?? null, gap),
    inputs: times(200, () => [order(), order(), Object.fromEntries(['a', 'b', 'c', 'd', 'e'].map((id) => [id, pick([null, 40, 40, 64.5, 0])])), pick([0, 8])]),
  },
  'send-to-backlog': {
    call: (session_id: string | null, worktree_path: string | null, skip: boolean) => sendToBacklogAsksFirst({ session_id, worktree_path }, skip),
    inputs: everyWay(optional, optional, [false, true]),
  },
  'session-toggle-row': {
    call: (kind: never, laneRole: string | null, archived_at: string | null) => sessionToggleRowFor(kind, laneRole, { archived_at }),
    inputs: everyWay(['none', 'preparing', 'initializing', 'queued', 'running', 'suspended', 'exited'], [null, 'todo', 'done'], [null, '2026-01-01T00:00:00.000Z']),
  },
  'shell-display-name': { call: shellName, inputs: everyWay(shells, [false, true], ['win32', 'linux']) },
  slugify: { call: slugify, inputs: [['Fix the login button on Safari'], [''], ['ÀÉ!'], ['a'.repeat(40)], ['exactly eighteen c'], ['  Trim -- me  '], [`${'a'.repeat(17)} b`]] },
  'offers-automations-switch': { call: (automations_disabled: boolean, open: boolean) => offersAutomationsSwitch({ automations_disabled }, open), inputs: everyWay([false, true], [false, true]) },
  'template-variables': {
    call: () => SHORTCUT_TEMPLATE_VARS.map(({ name, chip, description, availability }) => ({ name, chip, description: i18n._(description), hasAvailability: availability !== undefined })),
    inputs: [[]],
  },
  'shortcut-command': {
    call: resolveShortcutCommand,
    inputs: randomTexts(53, 300, 7, template).map((text) => [text, { cwd: values(5), branchName: values(5), taskTitle: values(5), projectPath: values(5) }]),
  },
};
