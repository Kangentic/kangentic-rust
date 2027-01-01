// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
import { viewMarkup } from '../record/markup';
import { designerStates } from '../record/agent';
import * as state from '../../../../../../src/renderer/components/artifacts/artifact-agent-state';
import type { ActivityReason, ActivityState } from '../../../../../../src/shared/types';
import type { Walk } from '../../../../../../scripts/port-walk';

// This repo's original does not have the mark yet, and only two of the states.
type Mark = { mark: string; toneClass: string; reason?: ActivityReason };
const { designerMark } = state as unknown as { designerMark: (of: string, activity: ActivityState | undefined, reason: ActivityReason | undefined) => Mark };
const reasons = [
  undefined,
  { kind: 'idle', since: 0 },
  { kind: 'idle', since: 0, stopped: true },
  { kind: 'permission', since: 0 },
  { kind: 'permission', since: 0, waitKind: 'question' },
  { kind: 'permission', since: 0, waitKind: 'approval' },
] as (ActivityReason | undefined)[];

const page = (id: string) => ({
  id, taskId: 't1', name: id, kind: 'page', original: null, versions: [{ number: 1, savedAt: '2026-12-01T09:00:00.000Z', bytes: 1000 }], nextVersion: 2, createdAt: '2026-12-01T09:00:00.000Z', updatedAt: '2026-12-01T09:00:00.000Z',
});
const url = 'https://wiki.example.com/spec';
const design = {
  id: 's', taskId: 'design:t1', projectId: 'p1', pid: null, status: 'running', shell: 'bash', cwd: '/work', startedAt: '2026-12-01T09:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, accountId: null,
  designAgentFor: 't1', designAgentName: 'claude', hasUserInput: true,
};
/** What the Designer does, and why. */
const does = {
  working: { sessionActivity: { s: 'thinking' } },
  asking: { sessionActivity: { s: 'permission' }, sessionActivityReason: { s: { kind: 'permission', since: 0, waitKind: 'approval' } } },
  waiting: { sessionActivity: { s: 'idle' }, sessionActivityReason: { s: { kind: 'idle', since: 0 } } },
  // A start that met a sign-in asks, while its activity still says that it works.
  'asking at its start': { sessions: [{ ...design, startStalled: true }], sessionActivity: { s: 'thinking' } },
};
const places = {
  overview: { listed: [page('one')] },
  'empty overview': { listed: [] },
  'open artifact': { listed: [page('one')], artifactsSelected: { t1: 'one' } },
  'link that opens': { listed: [], artifactsLink: { t1: url }, linkCopies: { [`p1:t1:${url}`]: { status: 'copying', showsLive: true } } },
  'live link': { listed: [], artifactsLink: { t1: url }, linkCopies: { [`p1:t1:${url}`]: { status: 'unopened', showsLive: true } } },
};
const shown = (where: object, what: object, props: object = {}) => ({
  draw: 'view',
  props: { task: { id: 't1', artifacts: [] }, ...props },
  state: { sessionsHydrated: true, introSeen: true, artifacts: { designAgent: { agent: 'claude' } }, sessions: [design], ...where, ...what },
});
const signs = [
  ...Object.values(places).flatMap((where) => [shown(where, does.working), shown(where, does.waiting), shown(where, does.working, { showing: false })]),
  shown(places['open artifact'], does.asking),
  shown(places['open artifact'], does['asking at its start']),
  // The task's own agent at work is no sign.
  shown(places['open artifact'], { artifacts: {}, sessions: [{ ...design, taskId: 't1', designAgentFor: undefined, designAgentName: undefined }], ...does.working }),
] as [Pick<Walk, 'draw' | 'props' | 'state'>][0][];

/** The intro card got this attribute in a later change of how Escape closes things, which is no part of the sign. */
const withoutLayer = (piece: string) => (piece.endsWith('data-testid=artifacts-intro') ? piece.replace(' | data-dismissable-layer=true', '') : piece);

export default {
  'designer-state': designerStates,
  'designer-mark': {
    call: designerMark,
    inputs: ['working', 'asking', 'waiting'].flatMap((of) => ([undefined, 'thinking', 'idle', 'permission'] as const).flatMap((activity) => reasons.map((reason): Parameters<typeof designerMark> => [of, activity, reason]))),
  },
  'view-markup': { ...viewMarkup, call: (walk: Parameters<typeof viewMarkup.call>[0]) => viewMarkup.call(walk).map(withoutLayer), inputs: [...viewMarkup.inputs, ...signs.map((walk): [typeof walk] => [walk])] },
};
