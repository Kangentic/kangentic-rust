// What the desktop app at d1b1d8652 answers, which is newer than 0.74.0. Record it with `--original <clone>`.
import { SessionIdScanner } from '../../../../../../src/main/pty/lifecycle/session-id-manager';
import { recordings as failureRecordings, type Failure } from '../recordings/failures';
import { refusedLive as refusedStart, remote, story, type Story } from '../recordings/flow';
import { longerWait } from '../recordings/trackers';
import { isQuotedSessionId, matchUnquotedSessionId, quotedIdTokens } from '../../../../../../src/main/pty/lifecycle/quoted-session-ids';

const QUOTED_UUID = '019d60ac-b67c-7a22-bcbb-af55c8295c38';
const OWN_UUID = '4231e6aa-5409-4749-9272-270e9aab079b';
const QUOTED_NATIVE = 'ses_4f1c2b7a9d30QuotedAbCdEf12';
const OWN_NATIVE = 'ses_77aa10bb93c1OwnZyXwVuTs98';
const THREAD = 'thr_quoted0123456789';

/** One search for each kind of adapter: a strict id, any id characters, any text without a space, and one that changes its find. */
const SEARCHES = {
  uuid: (text: string) => /session id:\s+([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/i.exec(text)?.[1] ?? null,
  native: (text: string) => /session id:\s+(ses_[A-Za-z0-9]+)/i.exec(text)?.[1] ?? null,
  word: (text: string) => /session id:\s+(\S+)/i.exec(text)?.[1] ?? null,
  /** Gives an id that the text does not hold, so there is nothing to take out. */
  rewrites: (text: string) => /session id:\s+(\S+)/i.exec(text)?.[1].toUpperCase() ?? null,
};
type Search = keyof typeof SEARCHES;

/** What was found, and each text the adapter's search was asked about. */
const matchStory = (text: string, search: Search, tokens: string[]) => {
  const asked: string[] = [];
  const found = matchUnquotedSessionId(text, (remaining) => { asked.push(remaining); return SEARCHES[search](remaining); }, tokens);
  return { found, asked };
};

/** Chunks of one terminal's output, and then all of it at once. */
const scanStory = (chunks: string[], search: Search, tokens: string[]) => {
  const scanner = new SessionIdScanner();
  return {
    chunks: chunks.map((chunk) => scanner.scanChunk(chunk, SEARCHES[search], tokens)),
    scrollback: scanner.scanScrollback(chunks.join(''), SEARCHES[search], tokens),
  };
};

/** The ids that a start gives the host, and the ones its row keeps. The row has other news since 0.74.0, which are not of this. */
const startStory = async (told: Story, shellLabel: string) => {
  const { calls } = await story(told, shellLabel) as { calls: unknown[][] };
  const idsIn = (name: string, at: number) => (calls.find((call) => call[0] === name)?.[at] as { quotedSessionIds?: string[] } | undefined)?.quotedSessionIds ?? null;
  return { host: idsIn('host.spawn', 1), row: idsIn('add', 2) };
};

/** The line that is typed, which a launcher file replaces by a fixed one, and the line that the shell shows. */
const typedStory = async (told: Story, shellLabel: string) => {
  const { calls } = await story(told, shellLabel) as { calls: unknown[][] };
  const row = calls.find((call) => call[0] === 'add')?.[2] as { typedLine?: string; typedLineEcho?: string } | undefined;
  return { line: row?.typedLine ?? null, echo: row?.typedLineEcho ?? null };
};
const typed: Array<[Story, string]> = [
  ...['bash', 'zsh', 'fish', 'pwsh'].map((shell): [Story, string] => [{ input: {}, agent: 'full', shell: `/bin/${shell}` }, shell]),
  ...[{ command: '' }, { command: 'claude <x*2000>', statusOutputPath: remote.statusOutputPath }, { ...remote, command: 'claude <x*2000>' }, remote].map((input): [Story, string] => [{ input, agent: 'full' }, 'bash']),
  [{ input: remote, agent: 'full', rejoin: 7 }, 'bash'],
];

type Outcome = NonNullable<Failure['liveRefusal']>['outcome'];
/** What became of a terminal that was let go of. 0.74.0 knows neither the outcomes nor what was sent to it before. */
const letGo = (outcome: string, oldKill?: string) => ({ outcome: outcome as Outcome, ranForMs: 1_200, ...(oldKill ? { oldKill } : {}) });

/** How many times the host was asked to start the session, and what it ended with. */
const settledStory = async (told: Story, shellLabel: string) => {
  const { answer, calls } = await story(told, shellLabel) as { answer: unknown; calls: unknown[][] };
  return { answer, starts: calls.filter((call) => call[0] === 'host.spawn').length, built: calls.filter((call) => call[0] === 'exit') };
};

const failedStart = failureRecordings['spawn-failure'];
/** A start the host refused beside a terminal that was let go of. */
const refusedBeside = (oldKill: string | undefined, outcome = 'let_go_outlived') => {
  const like = failedStart.inputs.find(([failure, attempt]) => failure.code === 'SPAWN_REFUSED_LIVE' && attempt.remoteStep === 'spawn')!;
  return [{ ...like[0], liveRefusal: letGo(outcome, oldKill) }, like[1], like[2]] as typeof like;
};

const sent = (id: string) => `The last run said session id: ${id} before it died.`;
const cutAt = (kept: number) => `session id: ${QUOTED_NATIVE.slice(0, kept)}Build\nsession id: ${OWN_NATIVE}\n`;
const native = [QUOTED_NATIVE.toLowerCase()];
/** Alike in `ses_` and the 12 characters after it, as two ids of the same moment are. */
const sibling = `${QUOTED_NATIVE.slice(0, 16)}OwnZyXwVuTs987`;

const matches: Array<[string, Search, string[]]> = [
  [sent(QUOTED_UUID), 'uuid', []], [sent(QUOTED_UUID), 'uuid', [QUOTED_UUID]], ['no id', 'uuid', [QUOTED_UUID]], ['no id', 'uuid', []],
  [`${sent(QUOTED_UUID)}\nsession id: ${OWN_UUID}\n`, 'uuid', [QUOTED_UUID]], [sent(QUOTED_UUID.toUpperCase()), 'uuid', [QUOTED_UUID]],
  [`${sent(QUOTED_UUID)} ${sent(QUOTED_UUID)} ${sent(THREAD)}`, 'word', [QUOTED_UUID]], [`${sent(QUOTED_UUID)} ${sent(THREAD)}`, 'word', [QUOTED_UUID, THREAD]],
  [`session id: ${QUOTED_UUID}'`, 'word', [QUOTED_UUID]], [`session id: '${QUOTED_UUID}'`, 'word', [QUOTED_UUID]], [`session id: ${OWN_UUID}'`, 'word', [QUOTED_UUID]],
  [sent(QUOTED_UUID), 'rewrites', [QUOTED_UUID]], [`session id: ${QUOTED_NATIVE}Buildsession id: ${OWN_NATIVE}`, 'native', native],
  ...[7, 15, 16, 19, 22, 25].map((kept): [string, Search, string[]] => [cutAt(kept), 'native', native]),
  [`session id: ${sibling}\n`, 'native', native], [`session id: ${QUOTED_NATIVE.slice(0, 20)}OwnZyXwVuT\n`, 'native', native], [`session id: ${QUOTED_NATIVE.slice(0, 19)}OwnZyXwVuTs\n`, 'native', native],
  [`session id: ${QUOTED_NATIVE.slice(0, 22)}\n${QUOTED_NATIVE.slice(22)} died`, 'native', native], [`session id: ${QUOTED_UUID}\n`, 'word', [`n${QUOTED_UUID}`]],
];

const starts: Story[] = [
  { input: { command: `agent '${sent(QUOTED_UUID)}'` }, agent: 'plain' }, { input: { command: 'agent hello' }, agent: 'plain' }, { input: { command: `echo ${QUOTED_UUID}` } },
  { input: { command: `agent --resume ${OWN_UUID} 'see ${QUOTED_UUID}'`, agentSessionId: OWN_UUID }, agent: 'plain' },
  { input: { statusOutputPath: remote.statusOutputPath, command: `agent <x*2000> ${QUOTED_UUID}` }, agent: 'full' },
  { input: { ...remote, command: `agent 'see ${QUOTED_UUID}'` }, agent: 'full' },
  ...[`agent\nsee ${QUOTED_UUID} and ${OWN_UUID}`, '', undefined].map((openingText): Story => ({
    input: { ...remote, command: `agent ${THREAD}`, agentSessionId: OWN_UUID }, agent: 'full', rejoin: 7, openingText,
  })),
];

export default {
  ...longerWait,
  'spawn-flow-typed-line': { call: typedStory, platform: 'linux' as const, files: { '/project/file': '', '/home/dev/file': '', '/bin/bash': '' }, inputs: typed },
  'spawn-flow-sent-ids': { call: startStory, platform: 'linux' as const, files: { '/project/file': '', '/home/dev/file': '', '/bin/bash': '' }, inputs: starts.map((told): [Story, string] => [told, 'bash']) },
  'spawn-flow-let-go': {
    call: settledStory, platform: 'linux' as const, files: { '/project/file': '', '/home/dev/file': '', '/bin/bash': '' },
    inputs: [
      { starts: [refusedStart, 2], settled: letGo('ended_let_go', 'over_10m') }, { starts: [refusedStart, 2], settled: letGo('let_go_outlived', 'under_1m') },
    ].map((told): [Story, string] => [{ input: remote, agent: 'full', ...told }, 'bash']),
  },
  'spawn-failure-let-go': {
    ...failedStart,
    inputs: [
      ...['none', 'parked', 'under_5s', 'under_1m', 'under_10m', 'over_10m', undefined].map((oldKill) => refusedBeside(oldKill)),
      refusedBeside('over_10m', 'retry_refused'), refusedBeside('none', 'hangup_failed'),
    ],
  },
  'quoted-id-tokens': {
    call: quotedIdTokens,
    inputs: [
      [`see ${QUOTED_UUID.toUpperCase()} and ${QUOTED_UUID}, then ses_abcdefgh in a paragraph`], [`resume ${OWN_UUID} after ${QUOTED_UUID}`, OWN_UUID], [`resume ${OWN_UUID} after ${QUOTED_UUID}`, ''],
      [`resume ${OWN_UUID} after ${QUOTED_UUID}`, null], ['Refactor the authentication middleware, then run typecheck.'], [''], ['1234567 12345678 abcdefg_ abcdefgh session_ --------'],
      [`agent "The last run was\`n${QUOTED_NATIVE} before it died."`], [`agent $'The last run was\\n${QUOTED_NATIVE} before it died.'`], [`a\\r${THREAD} \\t${THREAD} \\x${THREAD}`], [`Run \`${THREAD}\` again`],
      ['/project/.kangentic/sessions/a1b2c3d4/settings.json --session-id x'], [`\u65E5\u672C${QUOTED_UUID}\u{1F600}`], [`\\n${QUOTED_UUID}`, QUOTED_UUID],
    ] as Array<[string, (string | null)?]>,
  },
  'is-quoted-session-id': {
    call: isQuotedSessionId,
    inputs: [
      [QUOTED_UUID, [QUOTED_UUID]], [QUOTED_UUID.toUpperCase(), [QUOTED_UUID]], [`${QUOTED_UUID}'`, [QUOTED_UUID]], [`'${QUOTED_UUID}`, [QUOTED_UUID]], ['', [QUOTED_UUID]],
      [OWN_UUID, [QUOTED_UUID]], [OWN_UUID, []], [`session_${OWN_UUID}`, ['session_']], [`session_${QUOTED_UUID}`, [QUOTED_UUID]], [QUOTED_UUID, [`session_${QUOTED_UUID}`]], [sibling, native], [OWN_UUID, [QUOTED_UUID, OWN_UUID]],
    ] as Array<[string, string[]]>,
  },
  'match-unquoted-session-id': { call: matchStory, inputs: matches },
  'session-id-scanner-sent-ids': {
    call: scanStory,
    inputs: [
      [[`$ agent '${sent(QUOTED_UUID)}'\r\n`, 'Working on it\r\n', `session id: ${OWN_UUID}\r\n`], 'uuid', [QUOTED_UUID]], [[`$ agent '${sent(QUOTED_UUID)}'\r\n`], 'uuid', []],
      [[sent(QUOTED_UUID).slice(0, 40), sent(QUOTED_UUID).slice(40), `\r\nsession id: ${OWN_UUID.slice(0, 9)}`, OWN_UUID.slice(9)], 'uuid', [QUOTED_UUID]],
      [[`session id: \x1b[1m${QUOTED_NATIVE}\x1b[5;1HBuild\x1b[6;1Hsession id: ${OWN_NATIVE}\r\n`], 'native', native],
    ] as Array<[string[], Search, string[]]>,
  },
};
