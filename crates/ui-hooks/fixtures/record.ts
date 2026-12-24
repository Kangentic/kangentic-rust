// First: some originals read `window` while they load.
import './record/page';
import leftovers from './record/leftovers';
import sessions from './record/sessions';
import texts from './record/texts';
import times from './record/times';

export default { ...leftovers, ...sessions, ...texts, ...times };
