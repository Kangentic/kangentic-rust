// The tools for artifacts. `tests/recordings/artifacts.rs` plays the same.
import { registerArtifactTools } from '../../../../../../src/main/agent/mcp-http/artifact-tools';
import { browserCaptureDirectory, deliverLocally } from '../../../../../../src/main/agent/mcp-http/browser-capture-file';
import type { DesignRole } from '../../../../../../src/main/artifacts/design-roles';
import * as paneOriginal from '../../../../../../src/main/artifacts/local/pane-original';
import { callTool, collect, listTools, open, type World } from './world';

type Page = { url: string; title: string; read: { ok: true; note?: string } | { ok: false; detail: string } };
/** The stand-in's own. */
const { showPage } = paneOriginal as unknown as { showPage: (page: Page) => void };

interface Scene {
  world?: World;
  page?: Page;
  role?: DesignRole;
  nobody?: boolean;
  /** Nothing is there to save a picture with. */
  savesNothing?: boolean;
}
type Args = Record<string, unknown>;

const NOTE = 'No page was open, so this tool opened one and captured it as soon as it loaded. Check that the capture shows the screen you want and not a loading state. If it does not, get the page to that screen and call this tool again.';
const PAGE: Page = { url: 'https://app.example/pricing', title: 'Pricing', read: { ok: true } };
const OPENED: Page = { ...PAGE, read: { ok: true, note: NOTE } };
const CLOSED: Page = { ...PAGE, read: { ok: false, detail: 'No page is open.' } };

const register = (server: never, resolver: never, { role, nobody, savesNothing }: Scene, readConfig: () => object): void => registerArtifactTools(
  server, resolver, nobody ? null : 'task-1', nobody ? null : 'sess-a',
  {
    projectId: 'proj-1', browserOwner: 'task-1', getAutomationConfig: readConfig as never,
    ...(savesNothing ? {} : { captureDirectory: () => browserCaptureDirectory({ projectId: 'proj-1', projectPath: '/projects/proj-1', callerSessionId: 'sess-a', sessionCwd: '/projects/proj-1/.kangentic/worktrees/7' }), deliverCapture: deliverLocally }),
  }, role,
);

async function call(scene: Scene, tool: string, args: Args): Promise<unknown> {
  const { resolver, log } = open(scene.world ?? {});
  showPage(scene.page ?? PAGE);
  const tools = collect((server) => register(server, resolver as never, scene, () => { log.push({ read: 'browser' }); return {}; }));
  return { result: await callTool(tools, `kangentic_artifact_${tool}`.replace('artifact_design', 'design'), args), log };
}

const ROLES: DesignRole[] = ['drawer', 'task_agent', 'outside', 'unset'];
const refused = (command: string, answer: object = { success: false, error: 'It is not there.' }): World => ({ answers: { [command]: answer } });
const picks = (count: number): Record<string, string> => Object.fromEntries(Array.from({ length: count }, (_, index) => [`part-${index}`, `.p${index}`]));

/** Each tool that only hands on what it got: its command, the least it takes, and everything. */
const HANDED: [string, string, Args, Args][] = [
  ['save', 'artifact_save', { path: '/w/a.html' }, { path: '/w/a.html', name: 'A', artifactId: 'a1', taskId: '#4' }], ['list', 'artifact_list', {}, { taskId: '' }],
  ['read', 'artifact_read', { artifactId: 'a1' }, { artifactId: 'a1', version: 'original', taskId: '#4' }],
  ['picture', 'artifact_picture', {}, { artifactId: 'a1', path: '/w', version: 2, board: 0, file: 'b.html', width: 1280, selector: '#a', crop: { x: 0, y: 1.5, width: 2, height: 3 }, steps: [{ click: '#a' }, 'odd', null], taskId: '#4' }],
  ['rename', 'artifact_rename', { artifactId: 'a1', name: 'B' }, { artifactId: 'a1', name: '', taskId: '#4' }], ['delete', 'artifact_delete', { artifactId: 'a1' }, { artifactId: 'a1', version: 1, olderThan: 3, taskId: '#4' }],
  ['open', 'artifact_open', { artifactId: 'a1' }, { artifactId: 'a1', version: 3, taskId: '#4' }], ['notes', 'artifact_notes', { artifactId: 'a1', notes: 'Pick A2' }, { artifactId: 'a1', version: 2, notes: 'Pick A2', taskId: '#4', forEvaluation: false }],
  ['design_guide', 'design_guide', { action: 'read' }, { action: 'replace', rule: 'R', target: 'T', summary: 'S', noteId: 'n1', guideVersion: '0123abcd' }],
];
const CALLS: [Scene, string, Args][] = [
  ...HANDED.flatMap(([tool, command, least, all]): [Scene, string, Args][] => [
    [{ nobody: true, savesNothing: true }, tool, least], [{ role: 'drawer' }, tool, all], [{ role: 'task_agent' }, tool, { ...least, project: 'website' }], [{}, tool, { ...least, project: 'nope' }],
    [{ world: refused(command) }, tool, least], [{ world: refused(command, { success: false }) }, tool, least], [{ world: refused(command, { throws: 'boom' }) }, tool, least],
  ]),
  // A picture is shown after the words.
  [{ world: { answers: { artifact_picture: { message: 'Saved.', picture: { base64: 'aGk=', mimeType: 'image/png' } } } } }, 'picture', { path: '/w' }], [{ world: { savesPicture: 'a picture' } }, 'picture', { artifactId: 'a1' }],
  // The Original.
  [{ page: PAGE }, 'original', {}], [{ page: PAGE, role: 'task_agent' }, 'original', { path: ' \n', name: 'N', artifactId: 'a1', taskId: '#4', project: 'website' }], [{ page: CLOSED }, 'original', { path: '/w/shot.png' }], [{ page: CLOSED }, 'original', { path: '' }],
  [{ page: OPENED }, 'original', {}], [{ page: OPENED, world: refused('artifact_original') }, 'original', {}], [{ page: PAGE, world: refused('artifact_original', { success: false }) }, 'original', {}], [{ page: PAGE }, 'original', { project: 'nope' }],
  // The kit.
  [{ page: PAGE }, 'kit', {}], [{ page: PAGE, role: 'drawer' }, 'kit', { fragments: { 'task-card': '[data-testid=task-card]', 'column-header': '.column header', 7: 'nav' }, taskId: '#4', project: 'website' }],
  [{ page: CLOSED }, 'kit', { fragments: { a: 'b' } }], [{ page: OPENED }, 'kit', {}], [{ page: OPENED, world: refused('artifact_kit') }, 'kit', {}], [{ page: PAGE, world: refused('artifact_kit', { success: false }) }, 'kit', {}],
  [{ page: PAGE }, 'kit', { fragments: picks(20) }], [{ page: PAGE }, 'kit', { fragments: { ...picks(20), 'A b': 'x' } }],
  ...['../x', 'A b', 'con', '', 'nul', 'a--b', '-a'].map((name): [Scene, string, Args] => [{ page: PAGE }, 'kit', { fragments: { fine: 'x', [name]: 'y' } }]),
];

export default {
  'artifact-lists': {
    call: (role: DesignRole, nobody: boolean) => listTools((server) => register(server, {} as never, { role, nobody }, () => ({}))),
    inputs: ROLES.flatMap((role) => [[role, false], [role, true]]) as [DesignRole, boolean][],
  },
  'artifact-calls': { call, now: '2026-01-01T00:00:00.000Z', files: () => ({}), platform: 'linux', inputs: CALLS },
};
