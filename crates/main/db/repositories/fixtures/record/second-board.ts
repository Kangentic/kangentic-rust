// A second board beside the seven columns of a new project, with the same names and roles. It needs an original that knows boards.
import { row } from './harness';

const column = (name: string, position: number, values: object = {}) => row('swimlanes', { id: `bugs-${name}`, board_id: 'bugs', name, position, created_at: 't', ...values });

export const BUGS = [
  row('boards', { id: 'bugs', name: 'Bugs', position: 1, is_home: 0, created_at: 't' }),
  column('To Do', 0, { role: 'todo', auto_spawn: 0 }), column('Executing', 1), column('Done', 2, { role: 'done', auto_spawn: 0 }),
];
export const [BUGS_TO_DO, BUGS_EXECUTING, BUGS_DONE] = ['bugs-To Do', 'bugs-Executing', 'bugs-Done'];
