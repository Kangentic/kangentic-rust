import { ClaudeAdapter } from '../../../../../../../../src/main/agent/adapters/claude/claude-adapter';
import type { SpawnCommandOptions } from '../../../../../../../../src/main/agent/agent-adapter';
import type { CliTarget } from '../../../../../../../../src/main/agent/shared/cli-target';
import { sshTarget, wslTarget } from '../../../../droid/fixtures/record/droid';
import { each, HOME, onDisk } from '../../../adapter/fixtures/record/disk';
import { launched, withVariables, type Launch } from './claude-launch';

type Files = Record<string, string>;
/** What 0.74.0 does not have: where the screen mode was chosen. */
type Newer = ClaudeAdapter & { rendererChoiceSource(options: SpawnCommandOptions): string };

const decided = onDisk((input: Launch) => withVariables(input.env ?? {}, () => {
  const whole = launched(input);
  const adapter = new ClaudeAdapter() as Newer;
  return [adapter.buildEnv(whole), adapter.firstPromptMayBeTyped(whole), adapter.rendererChoiceSource(whole)];
}));

const FLICKER = 'CLAUDE_CODE_NO_FLICKER';
const CLASSIC = 'CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN';
const READER = 'CLAUDE_AX_SCREEN_READER';

interface Places { root: string; home: string; separator: string; homes: Array<{ target: CliTarget; home: string }> }
const LINUX: Places = { root: '/p/app', home: HOME, separator: '/', homes: [] };
const SITE = 'C:\\Users\\dev\\site';
const WINDOWS: Places = { root: SITE, home: 'C:\\Users\\dev', separator: '\\', homes: [{ target: wslTarget('claude'), home: '//wsl.localhost/Ubuntu/home/dev' }, { target: sshTarget('claude'), home: 'C:/mirror/host-1' }] };

/** The files by who wrote them: the user, the team, one developer, and the last two of a worktree. */
interface Written { user?: unknown; team?: unknown; local?: unknown; tree?: unknown; treeLocal?: unknown; account?: unknown }

const launches = ({ root, home, separator, homes }: Places): Launch[] => {
  const tree = [root, '.kangentic', 'worktrees', 'fix'].join(separator);
  const account = [home, 'accounts', '2'].join(separator);
  const filesOf = (written: Written, userHome = home): Files => {
    const places: Record<keyof Written, string> = {
      user: `${userHome}/.claude/settings.json`, team: `${root}/.claude/settings.json`, local: `${root}/.claude/settings.local.json`, tree: `${tree}/.claude/settings.json`, treeLocal: `${tree}/.claude/settings.local.json`, account: `${account}/settings.json`,
    };
    const files = Object.entries(written).map(([who, value]) => [places[who as keyof Written].replaceAll('\\', '/'), typeof value === 'string' ? value : JSON.stringify(value)]);
    return { [`${home.replaceAll('\\', '/')}/x`]: '', ...Object.fromEntries(files) };
  };
  const options = { agentPath: 'claude', cwd: root, projectRoot: root, permissionMode: 'default' } as Launch['options'];
  const at = (written: Written, env?: Record<string, string>): Launch => ({ options, files: filesOf(written), env });
  const inTree = (written: Written, env?: Record<string, string>): Launch => ({ options: { ...options, cwd: tree }, files: filesOf(written), env });
  const ofAccount = (written: Written, env?: Record<string, string>): Launch => ({ options: { ...options, accountFolder: account }, files: filesOf(written), env });
  const env = (values: unknown) => ({ env: values });
  const off = env({ [FLICKER]: '0' });
  const on = env({ [FLICKER]: '1' });
  const classic = env({ [CLASSIC]: '1' });
  const everywhere = ['user', 'team', 'local', 'tree', 'treeLocal'] as const;
  return [
    at({}), inTree({}),
    // Each file alone, in the project and in a worktree.
    ...[off, classic, env({ [READER]: '1' }), { axScreenReader: true }, { tui: 'default' }, { tui: 'fullscreen' }].flatMap((value) => everywhere.flatMap((who) => [...(who.startsWith('tree') ? [] : [at({ [who]: value })]), inTree({ [who]: value })])),
    // Two files that do not agree, in both directions.
    ...everywhere.flatMap((low, index) => everywhere.slice(index + 1).flatMap((high) => [inTree({ [low]: on, [high]: off }), inTree({ [low]: off, [high]: on })])),
    at({ user: classic, team: on }), at({ user: off, team: classic }), at({ team: { ...on, tui: 'default' } }), at({ team: { ...off, tui: 'fullscreen' } }),
    // What a value can be.
    ...[0, 1, false, true, '', ' ', ' Yes ', 'OFF', 'no', 'maybe', null, { nested: true }, ['0'], 1.5].flatMap((value) => [FLICKER, CLASSIC, READER].flatMap((name) => [at({ user: { tui: 'default', ...env({ [name]: value }) } }), at({ user: { tui: 'fullscreen', ...env({ [name]: value }) } }), at({ user: env({ [name]: value }) })])),
    ...[`${FLICKER}=0`, null, [], 7].map((value) => at({ user: env(value) })),
    // What is exported, beside a file.
    ...[{ [FLICKER]: '0' }, { [FLICKER]: '1' }, { [CLASSIC]: '1' }, { [READER]: '1' }, { [READER]: '0' }, { [READER]: '' }, { CLAUDECODE: '1', [FLICKER]: '0' }, { CLAUDECODE: '1', [READER]: '1' }].flatMap((exported) => [{}, { user: on }, { user: off }, { user: env({ [READER]: '0' }) }, { user: { axScreenReader: true } }, { team: { axScreenReader: true } }, { user: { tui: 'default' } }].map((written) => at(written, exported))),
    ...[false, null, 1, 'true'].map((axScreenReader) => at({ user: { axScreenReader } })), at({ user: { axScreenReader: true }, team: { axScreenReader: false } }), at({ user: { axScreenReader: false }, team: { axScreenReader: true } }), at({ user: { axScreenReader: true, ...env({ [READER]: '0' }) } }),
    // A folder account has a file of its own, and a shell may name another folder too.
    ofAccount({ user: off }), ofAccount({ account: off }), ofAccount({ account: { tui: 'default' } }), ofAccount({ account: { tui: 'default' }, user: { tui: 'fullscreen' } }), ofAccount({ account: on, user: off }), at({ account: off, user: on }, { CLAUDE_CONFIG_DIR: account }), ofAccount({ account: on, user: off }, { CLAUDE_CONFIG_DIR: `${home}${separator}.claude` }),
    // A byte order mark, which PowerShell 5.1 writes, and files that cannot be read.
    ...['user', 'team', 'local', 'tree', 'treeLocal'].map((who) => inTree({ [who]: `\ufeff${JSON.stringify(off)}` })), ...['{', '[]', 'null', '5', '', '\ufeff'].map((text) => at({ user: text })),
    // A name in another case, which only Windows takes for the same.
    ...[FLICKER, CLASSIC, READER].flatMap((name) => [at({ user: env({ [name.toLowerCase()]: name === FLICKER ? '0' : '1' }) }), at({ user: env({ [name.toLowerCase()]: '0', [name]: '1' }) }), at({ user: env({ [name]: '1', [name.toLowerCase()]: '0' }) })]), at({ user: env({ claude_code_no_flicker: '0', Claude_Code_No_Flicker: '1' }) }),
    // Another computer, whose own files count, and nothing that is exported here.
    ...homes.flatMap(({ target, home: userHome }): Launch[] => [
      {}, { user: off }, { user: on }, { user: { tui: 'default' } }, { user: { axScreenReader: true } }, { user: env({ claude_code_no_flicker: '0' }) }, { team: off }, { local: off }, { user: env({ [READER]: '0' }) },
    ].flatMap((written: Written) => [undefined, { [FLICKER]: '0', [READER]: '1' }].map((exported) => ({ options, target, env: exported, files: { ...filesOf({ user: {} }), ...filesOf(written, userHome) } })))),
  ];
};

const told = (platform: string, places: Places) => ({ platform, files: (input: Launch) => input.files ?? {}, call: decided, inputs: each(launches(places)) });
export default { 'claude-renderer-linux': told('linux', LINUX), 'claude-renderer-windows': told('win32', WINDOWS) };
