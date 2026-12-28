// What `scripts/port-walk.ts` plays, in the original and in the port: when the usage dashboard asks for its numbers
// again, what a click in its charts and tables does, when a text field of the settings saves, and what the editor, a
// hotkey, an account and a sign-in do. The cases are those of `usage-dashboard.spec.ts`, `setting-text-input-commit.spec.ts`,
// `hotkeys-settings.spec.ts` and `settings-accounts.spec.ts` in `tests/ui/`, and the times are those of the originals.
import type { Answers, State, Step, Walk } from '../../../../../../../scripts/port-walk';
import type { UsageDashboardStats } from '../../../../../../../src/shared/types';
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

// The player clicks with `click()`, which a shape in a drawing does not have.
Object.assign(SVGElement.prototype, {
  click(this: SVGElement) {
    const { x, y, width, height } = this.getBoundingClientRect();
    this.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, clientX: x + width / 2, clientY: y + height / 2 }));
  },
});

const usagePage = (name: string, steps: Step[], more: State = {}): Walk => ({
  name, draw: 'usage', state: { dashboard: dashboardOf('nothing ran'), statusBarVisible: true, ...more }, answers: says(dashboardOf('nothing ran').payload), steps,
});
/** The controls of `settings-live.tsx`, whose first hotkey is `settings.toggle` and whose second is `stats.toggle`. */
const controls = (name: string, steps: Step[]): Walk => ({ name, draw: 'controls', width: 700, steps });
const rebind: Step = { click: 'key-capture-input' };
const edit: Step[] = [{ click: 'edit' }, { focus: 'guide-text' }];
const row = (name: string, shown: string, steps: Step[]): Walk => ({ name, draw: 'row', width: 600, state: { row: shown }, steps });
const login = (name: string, shown: string, steps: Step[]): Walk => ({ name, draw: 'login', state: { login: shown }, answers: { 'accounts.cancelLogin': { ok: null } }, steps });

const slice = 'css:[data-testid="breakdown-agent"] .recharts-pie-sector';
const PROJECT_COLUMNS = ['project', 'tokensIn', 'tokensOut', 'metricValue', 'metricShare', 'lines', 'files', 'toolCalls', 'avgActive', 'avgWaiting', 'topAgent', 'lastActive', 'sessions'];
const HISTORY_COLUMNS = ['day', 'job', 'model', 'calls', 'failed', 'freshInput', 'cacheWrite', 'cacheRead', 'output', 'averageTime', 'cost'];
const sortedBy = (table: string, columns: string[]): Step[] => columns.map((column) => ({ click: `css:[data-testid="${table}"] th[data-column-key="${column}"]` }));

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
  dashboard('a bar goes to its day, and the chip back', 'a week by cost', [{ click: 'css:[data-testid="chart-daily"] .recharts-rectangle' }, drawn, { click: 'stats-drill-chip' }, drawn]),
  dashboard('a click on a slice keeps the tip of the slice under the pointer', 'a week by cost', [
    { hover: slice }, { click: slice }, { hover: `${slice}@1` }, { click: `${slice}@1` }, { hover: slice }, { press: 'page' },
  ]),
  dashboard('the projects are sorted by each column', 'every project and its last use', [
    ...sortedBy('per-project-table', PROJECT_COLUMNS), ...sortedBy('per-project-table', ['tokensIn', 'tokensIn', 'tokensIn']),
  ]),
  dashboard('the background calls are sorted by each column', 'a week by cost', [
    { wait: 1500 }, ...sortedBy('background-history', HISTORY_COLUMNS), ...sortedBy('background-history', ['cost', 'cost', 'day', 'day']),
  ]),
  usagePage('Escape closes the usage page, not while the settings are open', [
    { set: { settingsOpen: true } }, { key: 'Escape' }, { set: { settingsOpen: false } }, { key: 'Escape' },
  ]),
  usagePage('the usage page goes down to where the status bar was', [{ set: { statusBarVisible: false } }]),
  controls('an editor without an edit closes at once', [...edit, { key: 'Escape' }]),
  controls('an editor asks before it loses an edit', [
    ...edit, { type: 'New' }, { key: 'Escape' }, { click: 'text:Keep editing' }, { key: 'Mod+Shift+w' }, { click: 'text:Discard' }, ...edit,
  ]),
  controls('Cancel of an editor loses the edit', [...edit, { type: 'New' }, { click: 'guide-dialog-cancel' }]),
  controls('an editor saves by its button and by its hotkey', [
    ...edit, { type: 'New' }, { click: 'guide-dialog-save' }, ...edit, { type: 'Newer' }, { key: 'Mod+s' },
  ]),
  controls('an editor is as large as the window, and small again', [...edit, { click: 'dialog-maximize' }, { key: 'Mod+Shift+m' }]),
  controls('a hotkey is set and put back', [rebind, { key: 'Shift' }, { key: 'Mod+j' }, { click: 'hotkey-reset-settings.toggle' }]),
  controls('Escape, a press elsewhere and another hotkey end the wait for one', [
    rebind, { key: 'Escape' }, rebind, { press: 'page' }, rebind, { click: 'key-capture-input' },
  ]),
  controls('a hotkey of another program is refused, and the next one is taken', [rebind, { key: 'Mod+Shift+k' }, { key: 'Mod+Shift+j' }]),
  controls('a hotkey of the system is refused', [rebind, { key: 'Alt+F4' }, { key: 'Escape' }]),
  controls('after 4 seconds without a key it says so', [rebind, { wait: 1500 }, { wait: 4000 }, { key: 'Mod+j' }]),
  row('Switch to', 'no usage', [{ click: 'account-switch-to' }]),
  row('Try again', 'no plan', [{ click: 'account-try-again' }]),
  row('an account is removed from its menu', 'no usage', [{ click: 'account-menu' }, { click: 'account-remove' }]),
  row('an account signs in from its menu', 'signed out', [{ click: 'account-menu' }, { key: 'Escape' }, { click: 'account-menu' }, { click: 'account-sign-in' }]),
  login('a sign-in that starts is closed', 'starting', [{ press: 'page' }, { click: 'account-login-close' }]),
  login('a sign-in that runs is called off', 'running', [{ click: 'account-login-close' }]),
  login('a sign-in that ended is only closed', 'did not finish', [{ click: 'account-login-close' }]),
  login('a sign-in that worked closes by itself', 'running on its own screen', [{ set: { login: 'signed in' } }]),
  login('a sign-in of an account in the list stays to say so', 'running', [{ set: { login: 'in the list already' } }, { key: 'Escape' }]),
  field('Enter saves', [intoField, { type: 'release' }, { key: 'Enter' }]),
  field('leaving saves once', [intoField, { type: 'rel' }, { type: 'release' }, { press: 'page' }, intoField, { press: 'page' }]),
  field('leaving without an edit saves nothing', [intoField, { press: 'page' }]),
  field('an edit is saved when the field goes away', [intoField, { type: 'release' }, { set: { gone: true } }]),
  field('a field that goes away without an edit saves nothing', [intoField, { set: { gone: true } }]),
  field('a value from outside shows, and leaving saves nothing', [{ set: { value: 'develop' } }, intoField, { press: 'page' }]),
  field('a value from outside waits for the edit, which wins', [intoField, { type: 'release' }, { set: { value: 'develop' } }, { press: 'page' }]),
  field('a value from outside while nothing is typed yet', [intoField, { set: { value: 'develop' } }, { press: 'page' }]),
];
