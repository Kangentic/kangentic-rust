import { cliVersionTag } from '../../../../../../src/main/agent/shared/cli-version-tag';
import { resolveExecutionTarget } from '../../../../../../src/main/agent/shared/execution-target';
import { nextFirstMessageScanDelayMs } from '../../../../../../src/main/agent/shared/first-message-scan';
import { resolveLaunchOptions } from '../../../../../../src/main/agent/shared/launch-options';
import { isPlainRelativePath } from '../../../../../../src/main/agent/shared/remote-files';
import * as probe from '../../../../../../src/main/agent/shared/server-probe-messages';
import { resetSummarizeRateLimit, tryAcquireSummarizeSlot } from '../../../../../../src/main/agent/shared/summarize-rate-limit';
import { canReadTurnUserMessages } from '../../../../../../src/main/agent/shared/transcript-reader-capability';
import { canBeWorkflowAgent, canResumeConversationById } from '../../../../../../src/main/agent/shared/workflow-agent-capability';
import { SESSION_ID_CAPTURE_CEILING_MS } from '../../../../../../src/main/pty/lifecycle/session-id-manager';

const none = { type: 'none' };
const basic = { type: 'basic', username: 'dev', password: 'secret' };
const servers = { opencode: { url: 'http://127.0.0.1:4096', auth: basic }, goose: { url: '', auth: none }, kilo: { url: null, auth: none } };
const execution = { opencode: { mode: 'remote', workingDirectory: '/srv/app' }, goose: { mode: 'remote', workingDirectory: null }, kilo: { mode: 'remote', workingDirectory: null }, codex: { mode: 'local', workingDirectory: '/srv/app' }, kimi: { mode: 'remote', workingDirectory: null } };

const option = (id: string, fallback: boolean) => ({ id, label: id, description: id, default: fallback });
const options = [option('disableApps', true), option('2', false), option('1', true)];

const HOUR = 60 * 60 * 1000;
const slots = (calls: [number, number][]) => {
  resetSummarizeRateLimit();
  return calls.map(([limit, now]) => tryAcquireSummarizeSlot(limit, now));
};

const truths = (count: number): boolean[][] => (count === 0 ? [[]] : truths(count - 1).flatMap((row) => [[...row, false], [...row, true]]));
type WorkflowFacts = Parameters<typeof canBeWorkflowAgent>[0];
type ReaderFacts = Parameters<typeof canReadTurnUserMessages>[0];
const some = () => undefined;

export default {
  'cli-version-tag': {
    call: cliVersionTag,
    inputs: [[undefined], [null], [''], ['  '], ['1.2.3'], ['v2.0'], [' 0.179.0 (Codex CLI)\n'], ['\uFEFF1.0'], ['codex 1.0'], ['nightly'], ['1'], ['v'], [`1${'2'.repeat(47)}`], [`1${'2'.repeat(48)}`], ['1.0-alpha+b_c'], ['1/2'], ['1é'], ['١.0'], ['2.0\u00A0x'], ['1.0\u0085x']],
  },
  'resolve-execution-target': {
    call: resolveExecutionTarget as (...args: unknown[]) => unknown,
    inputs: [...Object.keys(execution), 'aider'].map((agent) => [agent, servers, execution]),
  },
  'first-message-scan': {
    call: (spawnedAt: number, now: number, ceiling: number) => {
      if (ceiling !== SESSION_ID_CAPTURE_CEILING_MS) throw new Error('The ceiling is another one');
      return nextFirstMessageScanDelayMs(spawnedAt, now);
    },
    inputs: [0, -5, 1, 89_999, 90_000, SESSION_ID_CAPTURE_CEILING_MS - 7_000, SESSION_ID_CAPTURE_CEILING_MS - 5_999, SESSION_ID_CAPTURE_CEILING_MS - 1_001, SESSION_ID_CAPTURE_CEILING_MS - 1_000, SESSION_ID_CAPTURE_CEILING_MS + 1].map((elapsed) => [1_000_000, 1_000_000 + elapsed, SESSION_ID_CAPTURE_CEILING_MS]),
  },
  'resolve-launch-options': {
    call: (name: string, launchOptions: typeof options, configured: Record<string, Record<string, boolean>>) => resolveLaunchOptions({ name, launchOptions }, configured),
    inputs: [['codex', [], {}], ['codex', [options[0]], {}], ['codex', [options[0]], { codex: { disableApps: false, other: true } }], ['codex', options.slice(0, 1), { claude: { disableApps: false } }], ['codex', [options[0], option('later', false)], { codex: { later: true } }]],
  },
  'is-plain-relative-path': {
    call: isPlainRelativePath,
    inputs: [[''], ['a'], ['.codex/config.toml'], ['/a'], ['a/'], ['a//b'], ['a/../b'], ['..'], ['./a'], ['a\\b'], ['...'], ['C:/x']],
  },
  'server-probe-messages': {
    call: () => [probe.noServerUrlStatus(), probe.wrongUsernameOrPasswordStatus(), probe.wrongPasswordStatus(), probe.passwordRequiredStatus(), probe.serverHttpErrorStatus(503), probe.serverHttpErrorStatus(1234), probe.unhealthyServerStatus(), probe.probeFailureStatus(new Error('connect ECONNREFUSED')), probe.probeFailureStatus('boom')],
    inputs: [[]],
  },
  'summarize-slots': {
    call: slots,
    inputs: [
      [[[0, 1], [-1, 1], [0, 1]]],
      [[[2, 0], [2, 1], [2, 2], [2, HOUR], [2, HOUR + 1], [2, HOUR + 2], [3, HOUR + 2]]],
      [[[1.5, 0], [1.5, 0], [1.5, 0]]],
      [[[1, 5], [0, 6], [1, 7], [2, 8]]],
    ],
  },
  'workflow-agent-capability': {
    call: (perSession: boolean, misses: boolean, typed: boolean, supportsCallerSessionId: boolean, captures: boolean, creates: boolean) => {
      const facts = { kangenticMcp: perSession ? 'per-session' : 'none', kangenticMcpMissesFirstTurn: misses, freshPromptDelivery: typed ? 'typed' : undefined, supportsCallerSessionId, capturesInteractiveSessionId: captures, createSessionId: creates ? some : undefined } as unknown as WorkflowFacts;
      return [canBeWorkflowAgent(facts), canResumeConversationById(facts)];
    },
    inputs: truths(6),
  },
  'turn-user-messages': {
    call: (parses: boolean, locates: boolean, queued: boolean) => canReadTurnUserMessages({ parseTranscriptWindow: parses ? some : undefined, locateSessionHistoryFile: locates ? some : undefined, readQueuedUserMessages: queued ? some : undefined } as unknown as ReaderFacts),
    inputs: truths(3),
  },
};
