// First: some originals read `window` while they load.
import './record/page';
import data from './record/data';
import keys from './record/keys';
import leftovers from './record/leftovers';
import panels from './record/panels';
import sessions from './record/sessions';
import sync from './record/sync';
import texts from './record/texts';
import times from './record/times';

export default { ...data, ...keys, ...leftovers, ...panels, ...sessions, ...sync, ...texts, ...times };
