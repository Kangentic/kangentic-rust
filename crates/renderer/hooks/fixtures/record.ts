// First: some originals read `window` while they load.
import './record/page';
import cycleTargets from './record/cycle-targets';
import data from './record/data';
import dictationHold from './record/dictation-hold';
import drag from './record/drag';
import keys from './record/keys';
import leftovers from './record/leftovers';
import panels from './record/panels';
import sessions from './record/sessions';
import sync from './record/sync';
import terminal from './record/terminal';
import terminalVisibility from './record/terminal-visibility';
import texts from './record/texts';
import times from './record/times';

export default { ...data, ...drag, ...keys, ...leftovers, ...panels, ...sessions, ...sync, ...terminal, ...terminalVisibility, ...texts, ...times, ...cycleTargets, ...dictationHold };
