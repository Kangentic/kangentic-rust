// First: some originals read `window` while they load.
import './record/page';
import keys from './record/keys';
import leftovers from './record/leftovers';
import panels from './record/panels';
import sessions from './record/sessions';
import texts from './record/texts';
import times from './record/times';

export default { ...keys, ...leftovers, ...panels, ...sessions, ...texts, ...times };
