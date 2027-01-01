// The Agent Monitor of a project with two boards, since the desktop app changed after 0.74.0. Recorded from a clone of its repo.
import { column, columns, NOW, project, session, snapshot, task, type World } from '../record';

const onBoard = (id: string, of: typeof columns) => of.map((one) => ({ ...one, board_id: id }));
const both = [...onBoard('home', columns), ...onBoard('bugs', [column('bugs-todo', 'To Do', 0, 'todo'), column('bugs-fixing', 'Fixing', 1), column('bugs-done', 'Done', 2, 'done')])];
const places = ['planning', 'bugs-todo', 'bugs-fixing', 'bugs-done', 'gone'];

const world: World = {
  projects: { a: { row: project('a'), columns: both, tasks: Object.fromEntries(places.map((place) => [place, task(place, { swimlane_id: place })])) } },
  sessions: places.map((place) => session(`s-${place}`, place)),
};

export default { 'monitor-snapshot-on-boards': { call: snapshot, now: NOW, files: {}, inputs: [[world]] } };
