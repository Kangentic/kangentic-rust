// Records every method of the original's repositories, with the rows each call leaves.
import files from './record/files';
import globalDatabase from './record/global';
import sessions from './record/sessions';
import small from './record/small';

export default { ...files, ...globalDatabase, ...sessions, ...small };
