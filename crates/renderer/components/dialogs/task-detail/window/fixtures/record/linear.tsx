/** Connecting Linear, and picking one of its teams. */
import { playDrawn } from './draw';
import { endings, replaceGlobals, type Step } from '../../../../../../hooks/fixtures/record/page';
import { write } from '../stand-ins/parts';
import type { SourcePickerProps } from '../../../../../../../../src/renderer/components/backlog/import-providers';
import { LinearSetupDialog } from '../../../../../../../../src/renderer/components/linear/LinearSetupDialog';
import { LinearTeamPicker } from '../../../../../../../../src/renderer/components/linear/LinearTeamPicker';
import { ArtifactPlatformLogo } from '../../../../../../../../src/renderer/components/VendorMark';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../../../src/renderer/utils/renderer-failure';
import type { ImportSource } from '../../../../../../../../src/shared/types';

/** The main process, with the calls to Linear a level deeper than all others. */
const bridge = window.electronAPI as unknown as Record<string, object>;
const withLinear = { shell: bridge.shell, backlog: { linear: bridge['backlog.linear'] } };

const steps = ({ note }: { note: (...line: unknown[]) => void }) => {
  replaceGlobals({ electronAPI: withLinear });
  setRendererFailureSink((_error, { area, op }) => note('reported', area, op));
  endings.push(() => { setRendererFailureSink(null); resetRendererFailureReports(); });
  return {};
};
const setup = playDrawn({
  view: ({ initialError }: { initialError?: string }) => <LinearSetupDialog initialError={initialError} onClose={() => write('closed')} onSaved={() => write('saved')} />,
  steps,
});
const PROVIDER = { id: 'linear', label: 'Linear', icon: <ArtifactPlatformLogo platformId="linear" size={16} /> } as unknown as SourcePickerProps['provider'];
interface Picks { existingSources?: ImportSource[]; busy?: boolean; error?: string | null }
const picker = playDrawn({
  view: ({ existingSources = [], busy = false, error = null }: Picks) => (
    <LinearTeamPicker
      provider={PROVIDER}
      existingSources={existingSources}
      onPick={(url) => write('picks', url)}
      onOpenExisting={({ id }) => write('opens', id)}
      onBack={() => write('back')}
      onAuthFailed={(why) => write('sign-in failed', why)}
      busy={busy}
      error={error}
    />
  ),
  steps,
});

const [STATUS, SIGN_IN, CANCEL, REOPEN, KEY, TEAMS] = ['authStatus', 'signIn', 'cancelSignIn', 'reopenSignIn', 'setApiKey', 'listTeams'].map((name) => `backlog.linear.${name}`);
const LINK = 'shell.openExternal';
const click = (name: string): Step => ['click', `linear-setup-${name}`];
const status = (signInAvailable: boolean): Step => ['answer', STATUS, { connected: false, signInAvailable }];
const show: Step = ['show', {}];
const choice: Step[] = [show, status(true)];
const waits: Step[] = [...choice, click('sign-in-btn')];
const keyed: Step[] = [show, status(false), ['type', 'linear-setup-key-input', ' lin_api_1 ']];
const CLOSED: Step = ['ended', 'linear-setup-dialog'];
const setupScenes: Step[][] = [
  // Which ways in there are.
  [...choice, click('api-key-btn'), click('back-btn'), click('cancel-btn'), ['gone']], [show, status(false), click('cancel-btn'), ['gone']], [show, ['fail', STATUS, 'no such handler'], ['gone']],
  [show, click('cancel-btn'), ['gone'], status(true)], [show, ['gone'], ['fail', STATUS, 'gone']], [show, ['click', 'Close dialog'], CLOSED, ['gone'], status(true)],
  // Why it opened stays until something is done about it.
  [['show', { initialError: 'Linear refused the sign-in.' }], status(true), click('api-key-btn'), click('back-btn'), ['gone']], [['show', { initialError: 'Linear refused the sign-in.' }], status(false), ['type', 'linear-setup-key-input', 'l'], ['gone']],
  [['show', { initialError: 'Linear refused the sign-in.' }], status(true), click('sign-in-btn'), ['gone'], ['answer', CANCEL, undefined]],
  // In the browser.
  [...waits, click('reopen-btn'), ['answer', REOPEN, undefined], ['answer', SIGN_IN, { ok: true }], ['gone']], [...waits, click('reopen-btn'), ['fail', REOPEN, 'no sign-in'], ['answer', SIGN_IN, { ok: false, cancelled: true }], ['gone']],
  [...waits, ['answer', SIGN_IN, { ok: false, error: 'Linear said no.' }], click('sign-in-btn'), ['answer', SIGN_IN, { ok: false }], ['gone']],
  [...waits, ['fail', SIGN_IN, "Error invoking remote method 'linear:signIn': Error: the port is taken"], click('api-key-btn'), ['gone']], [...waits, ['fail', SIGN_IN, ''], ['gone']],
  // Left before it was over.
  [...waits, click('back-btn'), ['answer', CANCEL, undefined], ['answer', SIGN_IN, { ok: false, cancelled: true }], ['gone']], [...waits, click('back-btn'), ['fail', CANCEL, 'no sign-in'], ['answer', SIGN_IN, { ok: true }], ['gone']],
  [...waits, click('back-btn'), click('sign-in-btn'), ['answer', SIGN_IN, { ok: false, error: 'the first one' }], ['answer', SIGN_IN, { ok: false, error: 'the second one' }], ['gone']],
  [...waits, click('cancel-btn'), ['gone'], ['answer', CANCEL, undefined], ['answer', SIGN_IN, { ok: true }]], [...waits, ['gone'], ['answer', SIGN_IN, { ok: false, error: 'too late' }]], [...waits, ['click', 'Close dialog'], CLOSED, ['gone']],
  // With a key.
  [...keyed, click('toggle-key-btn'), click('toggle-key-btn'), click('save-btn'), ['key', 'linear-setup-key-input', 'Enter'], ['answer', KEY, { ok: true }], ['gone']],
  [...keyed, ['key', 'linear-setup-key-input', 'a'], ['key', 'linear-setup-key-input', 'Enter'], ['answer', KEY, { ok: false, error: 'That key does not work.' }], ['type', 'linear-setup-key-input', 'lin_api_2'], click('save-btn'), ['answer', KEY, { ok: false }], ['gone']],
  [...keyed, click('save-btn'), ['fail', KEY, 'no keychain'], click('save-btn'), ['gone']],
  [show, status(false), ['key', 'linear-setup-key-input', 'Enter'], ['type', 'linear-setup-key-input', '   '], ['key', 'linear-setup-key-input', 'Enter'], ['gone']],
  [...choice, click('api-key-btn'), ['type', 'linear-setup-key-input', 'lin_api_1'], click('save-btn'), click('back-btn'), ['answer', KEY, { ok: false, error: 'That key does not work.' }], click('api-key-btn'), ['gone']],
  [show, status(false), click('open-settings-btn'), ['answer', LINK, undefined], click('open-settings-btn'), ['fail', LINK, 'no browser'], ['gone']],
  // The answer about the key comes after the dialog went.
  ...([['answer', KEY, { ok: true }], ['answer', KEY, { ok: false, error: 'too late' }], ['fail', KEY, 'too late']] as Step[]).map((late): Step[] => [...keyed, click('save-btn'), ['gone'], late]),
];

const team = (key: string, name: string) => ({ id: `team-${key}`, key, name, url: `https://linear.app/acme/team/${key}/all` });
const source = (id: string, repository: string, of = 'linear'): ImportSource => ({ id, source: of, repository, label: repository, url: `https://linear.app/acme/team/${repository}/all`, createdAt: '2026-10-20T17:00:00.000Z' }) as unknown as ImportSource;
const TEAMS_FOUND: Step = ['answer', TEAMS, { teams: [team('ENG', 'Engineering'), team('OPS', 'Operations'), team('WEB', 'A website with quite a long name')] }];
const saved = [source('s1', 'OPS'), source('s2', 'ENG', 'jira')];
const pickerScenes: Step[][] = [
  [['show', { existingSources: saved }], TEAMS_FOUND, ['click', 'linear-team-ENG'], ['click', 'linear-team-OPS'], ['show', { existingSources: saved, busy: true }], ['show', { error: 'That team is gone.' }], ['show', { error: '' }], ['click', 'import-submenu-back-btn'], ['gone']],
  [['show', { busy: true }], ['answer', TEAMS, { teams: [] }], ['gone']], [['show', {}], ['answer', TEAMS, { teams: [], error: 'Linear refused the sign-in.' }], ['gone']], [['show', {}], ['answer', TEAMS, { teams: [], error: '' }], ['gone']],
  [['show', {}], ['fail', TEAMS, "Error invoking remote method 'linear:listTeams': Error: no network"], ['gone']], [['show', {}], ['fail', TEAMS, ''], ['gone']],
  [['show', {}], ['click', 'import-submenu-back-btn'], ['gone'], ['answer', TEAMS, { teams: [], error: 'too late' }]], [['show', {}], ['gone'], ['fail', TEAMS, 'too late']],
];

const inputs = (played: Step[][]) => played.map((scene): [Step[]] => [scene]);
export default { 'linear-setup-dialog': { call: setup, inputs: inputs(setupScenes) }, 'linear-team-picker': { call: picker, inputs: inputs(pickerScenes) } };
