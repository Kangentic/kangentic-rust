import announcements from './record/announcements';
import aroundUpdater from './record/around-updater';
import quit from './record/quit';
import state from './record/state';
import updater from './record/updater';
import windows from './record/windows';

export default { ...state, ...windows, ...announcements, ...aroundUpdater, ...updater, ...quit };
