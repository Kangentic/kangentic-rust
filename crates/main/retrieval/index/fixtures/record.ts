// Records the original's index store, its searches and their pure parts, and what an agent is told
// when it answers from the index.
import answers from './record/answers';
import pure from './record/pure';
import search from './record/search';
import store from './record/store';

export default { ...answers, ...pure, ...search, ...store };
