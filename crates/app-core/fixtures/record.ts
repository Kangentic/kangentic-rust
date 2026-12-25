import announcements from './record/announcements';
import state from './record/state';
import windows from './record/windows';

export default { ...state, ...windows, ...announcements };
