/** What waits for the end of a drag, and what the Knowledge Graph's computers can do. The steps are the cases of the originals' tests, and the orders they leave out. */
import { computer, play, type Step } from './page';
import * as coalescer from '../../../../../src/renderer/lib/session-update-coalescer';
import { knowledgeGraphOn, knowledgeGraphSupported, knowledgeGraphUnavailableTag, knowledgeGraphUnsupportedLine } from '../../../../../src/renderer/lib/knowledge-graph-support';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import type { ReloadKey } from '../../../../../src/renderer/lib/session-update-coalescer';
import type { Session } from '../../../../../src/shared/types';

const usage = (inputTokens: number) => ({
  contextWindow: { usedPercentage: 0, usedTokens: inputTokens, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 0 },
  cost: { totalCostUsd: 0, totalDurationMs: 0 },
  model: { id: 'm', displayName: 'M' },
});

const playUpdates = (steps: Step[]) => play(steps, ({ note, dispatch }) => {
  coalescer.resetCoalescerForHmr();
  useSessionStore.setState({
    batchUpdateUsage: (reports: Map<string, { contextWindow: { usedTokens: number } }>) => note('usage', [...reports].map(([id, data]) => [id, data.contextWindow.usedTokens])),
    batchAddEvents: (events: { sessionId: string; event: { ts: number } }[]) => note('events', events.map(({ sessionId, event }) => [sessionId, event.ts])),
  } as never);
  const stops = new Map<string, () => void>();
  const listen = (name: string, then?: string): void => {
    stops.set(name, coalescer.onBoardDragEnd(() => {
      note('drag ended', name, coalescer.isBoardDragActive());
      if (then) stops.get(then)?.();
    }));
  };
  return {
    usage: (sessionId: string, tokens: number) => coalescer.enqueueUsage(sessionId, usage(tokens) as never),
    event: (sessionId: string, ts: number) => coalescer.enqueueEvent(sessionId, { ts, type: 'tool_start' } as never),
    /** Several updates in one turn of the page. */
    together: (...updates: [string, string, number][]) => {
      for (const [kind, sessionId, value] of updates) {
        if (kind === 'usage') coalescer.enqueueUsage(sessionId, usage(value) as never);
        else coalescer.enqueueEvent(sessionId, { ts: value, type: 'tool_start' } as never);
      }
      note('taken');
    },
    reload: (key: ReloadKey, name: string) => coalescer.enqueueReload(key, () => note('reload', name)),
    /** A reload that asks for another drag and a reload, while the first drag ends. */
    'reload that drags': (key: ReloadKey) => coalescer.enqueueReload(key, () => {
      note('reload', 'drags');
      coalescer.beginBoardDrag();
      coalescer.enqueueReload('board', () => note('reload', 'late'));
    }),
    begin: coalescer.beginBoardDrag,
    end: coalescer.endBoardDrag,
    'begin with usage': (sessionId: string, tokens: number) => {
      coalescer.enqueueUsage(sessionId, usage(tokens) as never);
      coalescer.beginBoardDrag();
      coalescer.endBoardDrag();
      note('over');
    },
    blur: () => dispatch('blur'),
    active: () => note('active', coalescer.isBoardDragActive()),
    listen,
    stop: (name: string) => stops.get(name)?.(),
  };
});

export const session = (change: Partial<Session> = {}): Session => ({
  id: 'session-1', taskId: 'task-1', projectId: 'project-1', pid: 100, status: 'running', shell: 'bash', cwd: '/repo', startedAt: '2026-04-30T00:00:00Z', exitCode: null, resuming: false, agentSessionId: null, ...change,
});
export default {
  'session-updates': {
    call: playUpdates,
    inputs: ([
      [['reload', 'board', 'a']],
      [['begin'], ['active'], ['reload', 'board', 'a'], ['end'], ['active'], ['wait', 60_000]],
      [['begin'], ['reload', 'board', 'a'], ['reload', 'backlog', 'b'], ['reload', 'board', 'c'], ['reload', 'config', 'd'], ['reload', 'applyConfig', 'e'], ['end']],
      [['together', ['usage', 's1', 1], ['event', 's1', 10], ['usage', 's2', 2], ['usage', 's1', 3], ['event', 's2', 11], ['event', 's1', 12]], ['usage', 's1', 4], ['event', 's1', 13]],
      [['begin'], ['usage', 's1', 1], ['event', 's1', 10], ['reload', 'board', 'a'], ['end']],
      [['begin'], ['reload', 'board', 'a'], ['usage', 's1', 1], ['event', 's1', 10], ['end']],
      [['begin with usage', 's1', 5]],
      [['begin'], ['reload', 'board', 'a'], ['wait', 29_999], ['wait', 1], ['active'], ['reload', 'board', 'b'], ['end']],
      [['begin'], ['end'], ['begin'], ['reload', 'board', 'a'], ['wait', 30_000]],
      [['begin'], ['wait', 20_000], ['begin'], ['reload', 'board', 'a'], ['wait', 20_000], ['wait', 10_000]],
      [['begin'], ['begin'], ['reload', 'board', 'a'], ['blur'], ['blur'], ['active']],
      [['blur'], ['reload', 'board', 'a'], ['end']],
      [['listen', 'one'], ['listen', 'two'], ['begin'], ['reload', 'board', 'a'], ['end'], ['stop', 'one'], ['begin'], ['blur'], ['begin'], ['wait', 30_000]],
      [['listen', 'one', 'two'], ['listen', 'two'], ['end'], ['end']],
      [['begin'], ['reload that drags', 'config'], ['end'], ['active'], ['end']],
    ] as Step[][]).map((steps) => [steps]),
  },
  'knowledge-graph-support': {
    call: (platform: string, arch: string, config: object | null) => {
      Object.assign(computer, { platform, arch });
      try {
        return [knowledgeGraphSupported(), knowledgeGraphOn((config ?? undefined) as never), knowledgeGraphUnavailableTag(), knowledgeGraphUnsupportedLine()];
      } finally {
        Object.assign(computer, { platform: 'win32', arch: 'x64' });
      }
    },
    inputs: [['win32', 'x64'], ['darwin', 'arm64'], ['darwin', 'x64'], ['linux', 'arm64']].flatMap(([platform, arch]) => [null, {}, { enabled: false }, { enabled: true }].map((config) => [platform, arch, config])),
  },
};
