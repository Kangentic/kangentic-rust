// What the Agent Monitor answers since the desktop app changed after 0.74.0: a project with two boards, and shells that are slow to
// run the agent's command. Record it from a clone of its repo at d1b1d8652, with `--original <clone>`.
import { BoardRepository } from '../../../../../src/main/db/repositories/board-repository';
import recordings, { column, columns, detail, NOW, project, type ProjectInput, session, type Settings, settings, snapshot, target, task, type World } from '../record';

const onBoard = (id: string, of: typeof columns) => of.map(({ id: columnId, ...one }) => ({ id: columnId, board_id: id, ...one }));
const both = [...onBoard('home', columns), ...onBoard('bugs', [column('bugs-todo', 'To Do', 0, 'todo'), column('bugs-fixing', 'Fixing', 1), column('bugs-done', 'Done', 2, 'done')])];
const places = ['planning', 'bugs-todo', 'bugs-fixing', 'bugs-done', 'gone'];

const twoBoards: World = {
  projects: { a: { row: project('a'), columns: both, tasks: Object.fromEntries(places.map((place) => [place, task(place, { swimlane_id: place })])) } },
  sessions: places.map((place) => session(`s-${place}`, place)),
};

const rows = recordings['monitor-snapshot'];
/** A world with one task for each of its sessions. */
const world = rows.inputs[5][0];
const slow = [{ startSlow: true }, { startSlow: false }, {}];

const board = (id: string, name: string | null, position: number) => ({ id, name, position, is_home: id === 'home', created_at: NOW });
const boards = (...rows: object[]) => ({ target: { ...target.target, columns: both, boards: rows } });
function detailOnBoards(projects: Record<string, ProjectInput & { boards?: object[] }>, of: Settings, projectId: string, taskId: string): unknown {
  Object.assign(BoardRepository.prototype, { list: () => projects[projectId].boards ?? [] });
  return detail(projects, of, projectId, taskId);
}

export default {
  'task-detail-bundle-on-boards': {
    call: detailOnBoards,
    files: {},
    inputs: [[boards(board('bugs', 'Bugfix', 0), board('home', 'Features', 1)), settings(), 'target', 't'], [boards(board('home', null, 0)), settings(), 'target', 't']] as Array<Parameters<typeof detailOnBoards>>,
  },
  'monitor-snapshot-on-boards': { call: snapshot, now: NOW, files: {}, inputs: [[twoBoards]] },
  /** Rows of sessions whose shells are slow to run the agent's command. 0.74.0 does not know these. */
  'monitor-slow-starts': {
    ...rows,
    inputs: [[{ ...world, sessions: world.sessions.map((session, index) => ({ ...session, ...slow[index % slow.length] })) }]] as typeof rows.inputs,
  },
};
