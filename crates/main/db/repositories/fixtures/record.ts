// Records every method of the original's repositories, with the rows each call leaves.
import board from './record/board';
import files from './record/files';
import globalDatabase from './record/global';
import runs from './record/runs';
import sessions from './record/sessions';
import sessionRows from './record/session-rows';
import small from './record/small';
import tasks from './record/tasks';
import workflows from './record/workflows';

// A stored plan names the board of each task since then, so `newer/` has what writes one.
const { workflows: _newer, ...plans } = workflows;

export default { ...board, ...files, ...globalDatabase, ...runs, ...sessionRows, ...sessions, ...small, ...tasks, ...plans };
