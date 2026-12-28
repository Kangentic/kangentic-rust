// First: some originals read `window` while they load.
import './record/page';
import data from './record/data';
import drag from './record/drag';
import keys from './record/keys';
import leftovers from './record/leftovers';
import panels from './record/panels';
import sessions from './record/sessions';
import sync from './record/sync';
import terminal from './record/terminal';
import texts from './record/texts';
import times from './record/times';

export default { ...data, ...drag, ...keys, ...leftovers, ...panels, ...sessions, ...sync, ...terminal, ...texts, ...times };
