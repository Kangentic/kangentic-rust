/** Errors, sizes, titles and what toasts say. The cases of the originals' tests, and the branches they leave out. */
import { asSentence, capitalizeFirstWord, describeIpcError, ipcErrorClassName, ipcErrorWasReported, ipcFailureToastFields } from '../../../../../src/renderer/lib/ipc-error';
import { REPORTED_FAILURE_MARKER } from '../../../../../src/shared/error-reporting/reported-failure-marker';
import { formatBytes } from '../../../../../src/renderer/lib/format-bytes';
import { isPlaceholderTitle } from '../../../../../src/renderer/lib/placeholder-title';
import { choosePrPillForm } from '../../../../../src/renderer/lib/pr-pill-fit';
import { prCardPresentation, prMergeReadinessTooltip, prPillPresentation, prStatePresentation } from '../../../../../src/renderer/lib/pr-state';
import { landsOnUpdates, newSinceVersion, newUpdateToastDecision } from '../../../../../src/renderer/lib/update-notices';
import { stopScriptFailureBody } from '../../../../../src/renderer/lib/stop-script-toast';
import { layoutCommitGraph } from '../../../../../src/renderer/lib/commit-graph-layout';
import type { PRMergeReadiness, PRState } from '../../../../../src/shared/types';

/** An error as the port has it: a class, or null for a thrown value that is no error. */
type Caught = { name: string | null; message: string };
const thrown = ({ name, message }: Caught): unknown => (name === null ? message : Object.assign(new Error(message), { name }));
const error = (message: string): Caught => ({ name: 'Error', message });

const channel = "Error invoking remote method 'task:move': ";
const errors: Caught[] = [
  error(`${channel}TypeError: Cannot read properties of undefined (reading 'cwd')${REPORTED_FAILURE_MARKER}`),
  error(`${channel}BranchCheckoutBlockedError: Cannot switch branches in C:\\proj: "Task A" is already running an agent there.`),
  error(`${channel}Error: Worktree setup failed`),
  error(`${channel}SignInRefusedError: Jira rejected the saved token.`),
  error(`${channel}RefusalError: see SignInRefusedError: docs`),
  error(channel),
  error(`${channel}Error: `),
  error(`${channel}Error:no space`),
  error('Worktree setup failed: disk full'),
  error('fatal: not a git repository'),
  error('Cannot read C:\\proj'),
  error('error: lower case'),
  error('Éric Error: not a class'),
  error(`Disk full${REPORTED_FAILURE_MARKER}  \n`),
  error(`Disk full${REPORTED_FAILURE_MARKER} while saving`),
  error(REPORTED_FAILURE_MARKER),
  error('  spaces and a BOM \uFEFF'),
  error('TypeError:\uFEFFa BOM after the class'),
  error('TypeError:\u0085a next line'),
  error(''),
  { name: null, message: 'a string' },
  { name: null, message: `a string${REPORTED_FAILURE_MARKER}` },
];

const reasons = [
  'Worktree setup failed', 'Worktree setup failed.', 'Is the drive connected?', 'Out of disk!', 'fatal: not a git repository', 'disk full',
  'kangentic.json is not valid JSON', './scripts/setup.sh exited with code 1', '  Worktree setup failed \n', '', '   ', '\uFEFF', 'a', 'x, y', 'a;b',
  'fetch\uFEFFfailed', 'fetch\u0085failed', "/usr/bin/env: 'node': No such file", 'From Ubuntu: HTTP 401', 'élan vital', '😀 done', 'ends in a quote."', 'line\ntwo',
];

const states: (PRState | null)[] = ['open', 'draft', 'merged', 'closed', null];
const readinesses: (PRMergeReadiness | null)[] = ['ready', 'failing', 'blocked', 'conflicting', 'queued', 'running', 'unknown', null];
const everyState = states.flatMap((state) => readinesses.map((readiness) => [state, readiness] as const));
type Glyph = { displayName?: string } | null;
const iconName = (icon: unknown): string | null => (icon as Glyph)?.displayName ?? null;

const fit = { availableWidth: 200, wordFormWidth: 120, iconFormWidth: 78, hasStateIcon: true, hasWord: true };
const noIcon = { ...fit, hasStateIcon: false, wordFormWidth: 100, iconFormWidth: 60 };
const update = { configLoading: false, phase: 'ready' as const, pendingVersion: '0.66.0', lastSeenReleaseNotesVersion: '0.65.0', pageOpen: false, landing: false };
const failures = [
  { kind: 'exit-code', exitCode: 2, detail: 'compose: no such service' },
  { kind: 'exit-code', exitCode: 1, detail: 'Could not reach the daemon.' },
  { kind: 'exit-code', exitCode: 127, detail: '' },
  { kind: 'exit-code', exitCode: 3221225786, detail: '  ' },
  ...[30_000, 1_000, 60_000, 120_000, 59_499, 59_500, 89_000, 90_000, 0, 2_500, 90_000_000].map((timeoutMs) => ({ kind: 'timeout', timeoutMs })),
  { kind: 'error', detail: 'spawn failed' },
  { kind: 'error', detail: '' },
] as Parameters<typeof stopScriptFailureBody>[0]['failure'][];

const commit = (hash: string, ...parents: string[]) => ({ hash, parents });

export default {
  'describe-ipc-error': {
    call: (caught: Caught, fallback?: string) => describeIpcError(thrown(caught), fallback),
    inputs: [...errors.map((caught) => [caught]), ...errors.map((caught) => [caught, 'Move failed'])],
  },
  'ipc-error-class-name': { call: (caught: Caught) => ipcErrorClassName(thrown(caught)), inputs: errors.map((caught) => [caught]) },
  'ipc-error-was-reported': { call: (caught: Caught) => ipcErrorWasReported(thrown(caught)), inputs: errors.map((caught) => [caught]) },
  'ipc-failure-toast-fields': {
    call: (caught: Caught, reasonFallback?: string, sentenceFallback?: string) => ipcFailureToastFields(thrown(caught), reasonFallback, sentenceFallback),
    inputs: errors.flatMap((caught) => [[caught], [caught, 'try again'], [caught, '', 'Nothing was saved.']]),
  },
  'capitalize-first-word': { call: capitalizeFirstWord, inputs: reasons.map((reason) => [reason]) },
  'as-sentence': { call: asSentence, inputs: [...reasons.map((reason) => [reason]), ...reasons.map((reason) => [reason, 'Try again.'])] },
  'format-bytes': {
    call: formatBytes,
    inputs: [
      0, 1, 1023, 1023.5, 1024, 1535, 1536, 2560, 3584, 10_752, 1024 * 1023.5, 1024 * 1024 - 1, 1024 * 1024, 1.25 * 1024 * 1024, 1.35 * 1024 * 1024, 9.95 * 1024 * 1024,
      9.99 * 1024 * 1024, 10 * 1024 * 1024, 10.5 * 1024 * 1024, 11.5 * 1024 * 1024, 1023.6 * 1024 * 1024, 1024 ** 3, 1.125 * 1024 ** 3, 1.375 * 1024 ** 3, 5e12, -5,
    ].map((bytes) => [bytes]),
  },
  'is-placeholder-title': {
    call: isPlaceholderTitle,
    inputs: [
      '', '   ', null, 'fix', 'Fix Bug', 'FIX IT', 'fixes', 'wip', 'WIP', 'TBD', 'todo', 'Untitled', 'test', 'temp', 'Temporary', 'task', 'new task', 'task-1', ' task-1\n', 'TASK-1',
      'Wire up auto-rename toast', 'Fix login bug on Safari', 'Fixing race condition', 'todo: refactor adapters', '  fix bug  ', '  real task  ', 'fix  bug', 'te\u017Ft', 'tas\u212A', '\uFEFFwip\uFEFF', '\u0085wip',
    ].map((title) => [title, 'task-1']),
  },
  'choose-pr-pill-form': {
    call: choosePrPillForm,
    inputs: [
      ...[120, 119.5, 119.4, 119, 78, 77.5, 77].map((availableWidth) => ({ ...fit, availableWidth })),
      ...[100, 99].map((availableWidth) => ({ ...noIcon, availableWidth })),
      { ...fit, hasStateIcon: false, hasWord: false },
      { ...fit, hasWord: false },
    ].map((input) => [input]),
  },
  'pr-state-presentation': { call: prStatePresentation, inputs: everyState },
  'pr-pill-presentation': {
    call: (state: PRState | null, readiness: PRMergeReadiness | null) => {
      const shown = prPillPresentation(state, readiness);
      return { ...shown, glyph: iconName(shown.glyph) };
    },
    inputs: everyState,
  },
  'pr-card-presentation': {
    call: (state: PRState | null, readiness: PRMergeReadiness | null) => {
      const shown = prCardPresentation(state, readiness);
      return { ...shown, glyph: iconName(shown.glyph), stateIcon: iconName(shown.stateIcon) };
    },
    inputs: everyState,
  },
  'pr-merge-readiness-tooltip': { call: prMergeReadinessTooltip, inputs: everyState },
  'lands-on-updates': {
    call: (appVersion: string | null, lastSeenVersion: string) => landsOnUpdates({ appVersion, lastSeenVersion }),
    inputs: [['0.66.0', '0.63.0'], ['0.66.0', '0.66.0'], ['0.66.0', ''], [null, '0.63.0'], ['', '']],
  },
  'new-since-version': {
    call: newSinceVersion,
    inputs: [['0.63.0', '0.66.0'], ['0.9.0', '0.10.0'], [null, '0.66.0'], ['', '0.66.0'], ['0.67.0', '0.66.0'], ['0.66.0', '0.66.0'], ['0.66.0-beta.1', '0.66.0'], ['0.66.0', '']],
  },
  'new-update-toast-decision': {
    call: newUpdateToastDecision,
    inputs: [
      {}, { lastSeenReleaseNotesVersion: '0.66.0' }, { pageOpen: true }, { pageOpen: true, landing: true }, { landing: true }, { phase: 'downloading' as const },
      { phase: 'checking' as const, pendingVersion: undefined }, { phase: 'blocked' as const }, { configLoading: true }, { phase: 'waiting' as const }, { pendingVersion: '' }, { pendingVersion: undefined },
    ].map((change) => [{ ...update, ...change }]),
  },
  'stop-script-failure-body': {
    call: (taskTitle: string, failure: (typeof failures)[number]) => stopScriptFailureBody({ taskTitle, failure }),
    inputs: [...failures.map((failure) => ['Fix login', failure] as const), ['Añadir 😀 {x}', failures[0]] as const],
  },
  'layout-commit-graph': {
    call: layoutCommitGraph,
    inputs: [
      [],
      [commit('c3', 'c2'), commit('c2', 'c1'), commit('c1')],
      [commit('m', 'a', 'b'), commit('a', 'c'), commit('b', 'c'), commit('c')],
      [commit('o', 'x', 'y', 'z'), commit('x'), commit('y'), commit('z')],
      [commit('c2', 'c1'), commit('c1', 'c0-below-floor')],
      [commit('m1', 'a1', 'shared'), commit('m2', 'a2', 'shared'), commit('x', 'y'), commit('y'), commit('a1'), commit('a2'), commit('shared')],
      [commit('a', 'b'), commit('b'), commit('c', 'd'), commit('d')],
      [commit('a', 'b'), commit('c', 'b'), commit('d', 'b'), commit('b'), commit('e', 'f', 'g')],
      [commit('a', 'b', 'b'), commit('b', 'a'), commit('a')],
      [commit('a', 'b', 'a')],
    ].map((commits) => [commits]),
  },
};
