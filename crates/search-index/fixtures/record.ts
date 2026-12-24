// Records the original's index store, its searches, and the pure parts of one.
import pure from './record/pure';
import search from './record/search';
import store from './record/store';

export default { ...pure, ...search, ...store };
