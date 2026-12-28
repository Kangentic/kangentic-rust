// The Notifications and Artifacts tabs.
import { AGENTS, CLAUDE, CODEX, DROID } from './agents';
import type { TabState } from './state';

const notices = (own: Record<string, unknown>): TabState => ({ global: { notifications: own } });
const artifacts = (own: Record<string, unknown>, agents = AGENTS): TabState => ({ agents, global: { artifacts: own } });
const designs = (agent: Record<string, unknown>, agents = AGENTS) => artifacts({ designAgent: agent }, agents);

const at = '2026-11-02T08:05:00.000Z';
export const REWORDED = { id: 'purpose', at: null, text: 'The owner looks at every save.', after: null };
export const LEARNED = { id: 'added-1', at, text: 'Label each option with a letter.', after: 'purpose' };
export const DROPPED = { id: 'purpose', at: '2026-10-30T09:05:00.000Z', text: null, after: null };

export const noticeTabs: [string, TabState][] = [
  ['notifications', {}],
  ['notifications', notices({ muted: true, appBadge: false, toasts: { maxCount: 3, durationSeconds: 12, onAgentCrash: false }, desktop: { onAgentCrash: false, onPlanComplete: false } })],
  ['notifications', notices({
    sounds: { onAgentIdle: 'custom', onAgentCrash: 'custom', onPlanComplete: 'system', onWorkflowComplete: 'off', onWorkflowStalled: 'tick', onSpawnStalled: 'fall' },
    customSounds: { onAgentIdle: 'a long name of a doorbell.wav' },
  })],
  ['notifications', notices({ sounds: { onAgentIdle: 'gong' } })],
  // Written by hand: a fraction, and one change of the guide that is broken.
  ['notifications', notices({ toasts: { maxCount: 2.5, durationSeconds: 0.5 } })],
  ['artifacts', artifacts({ designGuideChanges: [REWORDED, { id: 4 }, LEARNED] })],
  ['artifacts', {}],
  ['artifacts', { agents: AGENTS }],
  ['artifacts', designs({ agent: 'claude' })],
  ['artifacts', designs({ agent: 'claude', model: 'claude-sonnet-5-5', effort: 'low', permissionMode: 'plan' })],
  ['artifacts', designs({ agent: 'codex', permissionMode: 'plan' }, [CLAUDE, { ...CODEX, kangenticMcp: 'per-session' }])],
  ['artifacts', designs({ agent: 'droid', permissionMode: 'gone' }, [{ ...DROID, kangenticMcp: 'per-session', permissions: [{ mode: 'default', label: 'Default' }], defaultPermission: 'default' }])],
  ['artifacts', designs({ agent: 'codex' })],
  ['artifacts', designs({ agent: null, model: null })],
  ['artifacts', artifacts({ onDone: 'delete', designGuideChanges: [REWORDED] })],
  ['artifacts', artifacts({ onDone: 'someone-elses', designGuideChanges: [REWORDED, LEARNED] })],
  ['artifacts', artifacts({ designGuideChanges: [DROPPED, LEARNED] })],
];
