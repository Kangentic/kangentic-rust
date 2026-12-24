// Records every method of the original's repositories, with the rows each call leaves.
import globalDatabase from './record/global';
import small from './record/small';

export default { ...globalDatabase, ...small };
