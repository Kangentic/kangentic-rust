// What `scripts/port-walk.ts` plays, in the original and in the port: when the usage dashboard asks for its numbers
// again, and when a text field of the settings saves. The cases are those of `usage-dashboard.spec.ts` and
// `setting-text-input-commit.spec.ts` in `tests/ui/`, and the times are those of the original's `StatsDashboardBody.tsx`.
import type { Answers, State, Step, Walk } from '../../../../scripts/port-walk';
import type { UsageDashboardStats } from '../../../../src/shared/types';
import { DASHBOARDS, session, usage } from '../../fixtures/record/dashboard-cases';

const dashboardOf = (name: string) => {
  const found = DASHBOARDS.find((shown) => shown.name === name);
  if (!found) throw new Error(`there is no dashboard ${name}`);
  return found;
};
const says = (payload: UsageDashboardStats | null): Answers => ({ 'usage.getDashboardStats': { ok: payload, after: 20 } });
const dashboard = (name: string, shown: string, steps: Step[], more: State = {}): Walk => {
  const drawn = dashboardOf(shown);
  return { name, draw: 'dashboard', width: 1000, state: { dashboard: drawn, ...more }, answers: says(drawn.payload), steps };
};
/** The answer has come, and the charts have moved. */
const drawn: Step = { wait: 700 };
const usageOf = (cost: number): Step => ({ set: { sessionUsage: { first: usage(cost) } } });

const field = (name: string, steps: Step[]): Walk => ({ name, draw: 'field', width: 400, state: { value: 'main' }, steps });
const intoField: Step = { focus: 'branch' };

export const walks: Walk[] = [
  // A page nobody looks at runs `setInterval` up to a second late, so each wait ends well after a poll.
  dashboard('the live range is asked for every 15 seconds', 'live by cost', [{ wait: 13_000 }, { wait: 5000 }, { wait: 14_000 }]),
  dashboard('another range is asked for every 30 seconds', 'a week by cost', [{ wait: 18_000 }, { wait: 6000 }, { wait: 10_000 }]),
  dashboard('a poll of a hidden window asks nothing', 'live by cost', [{ set: { hidden: true } }, { wait: 18_000 }, { set: { hidden: false } }, { wait: 15_000 }]),
  dashboard('a dashboard that is gone asks nothing', 'live by cost', [usageOf(5), { set: { gone: true } }, { wait: 18_000 }]),
  dashboard('new usage is asked for once it is quiet for 2 seconds', 'live by cost', [usageOf(5), { wait: 1500 }, usageOf(6), { wait: 1500 }, { wait: 700 }, drawn]),
  dashboard('a session that starts is asked for too', 'live by cost', [{ set: { sessions: [session('first', 'one'), session('third', 'one')] } }, { wait: 1500 }, { wait: 700 }, drawn]),
  dashboard('new usage in a hidden window asks nothing', 'live by cost', [{ set: { hidden: true } }, usageOf(5), { wait: 2500 }]),
  dashboard('a range that is picked is asked for and saved', 'a week by cost', [{ click: 'text:Today' }, drawn, { click: 'text:Today' }, { click: 'text:All Time' }, drawn, { click: 'text:Live' }, drawn]),
  dashboard('a range that was just read is shown without asking', 'a week by cost', [{ click: 'text:Today' }, drawn, { click: 'text:Live' }, drawn, { click: 'text:Today' }, drawn]),
  dashboard('a scope that is picked is asked for and saved', 'a week by cost', [
    { click: 'stats-scope-trigger' }, { click: 'stats-scope-option-all' }, drawn, { click: 'stats-scope-trigger' }, { click: 'stats-scope-option-project@1' }, drawn,
  ]),
  dashboard('cost or tokens is asked of nobody', 'a week by cost', [{ click: 'text:Tokens' }, drawn, { click: 'text:Cost' }, drawn]),
  dashboard('an answer from an index that restarts keeps the numbers', 'live by cost', [
    { answers: says({ ...dashboardOf('nothing ran').payload!, indexRestarting: true }) }, usageOf(5), { wait: 2500 },
    { answers: says(dashboardOf('nothing ran').payload) }, usageOf(6), { wait: 2500 }, drawn,
  ]),
  dashboard('a refusal says why, and the next answer clears it', 'live by cost', [
    { answers: { 'usage.getDashboardStats': { error: 'the index is locked', after: 20 } } }, usageOf(5), { wait: 2500 },
    { answers: says(dashboardOf('live by cost').payload) }, usageOf(6), { wait: 2500 }, drawn,
  ]),
  dashboard('a day is left for the range around it', 'one day', [{ click: 'stats-drill-chip' }, drawn]),
  dashboard('months are picked, in either order, and left again', 'a week by cost', [
    { click: 'stats-custom-trigger' }, { choose: ['stats-custom-from', '2026-8'] }, { choose: ['stats-custom-to', '2026-5'] }, { click: 'stats-custom-apply' }, drawn,
    { click: 'stats-custom-clear' }, drawn,
  ]),
  field('Enter saves', [intoField, { type: 'release' }, { key: 'Enter' }]),
  field('leaving saves once', [intoField, { type: 'rel' }, { type: 'release' }, { press: 'page' }, intoField, { press: 'page' }]),
  field('leaving without an edit saves nothing', [intoField, { press: 'page' }]),
  field('an edit is saved when the field goes away', [intoField, { type: 'release' }, { set: { gone: true } }]),
  field('a field that goes away without an edit saves nothing', [intoField, { set: { gone: true } }]),
  field('a value from outside shows, and leaving saves nothing', [{ set: { value: 'develop' } }, intoField, { press: 'page' }]),
  field('a value from outside waits for the edit, which wins', [intoField, { type: 'release' }, { set: { value: 'develop' } }, { press: 'page' }]),
  field('a value from outside while nothing is typed yet', [intoField, { set: { value: 'develop' } }, { press: 'page' }]),
];
