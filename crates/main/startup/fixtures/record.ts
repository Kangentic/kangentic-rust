// Records what the original does when the app starts, updates itself and shuts down.
import '../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../agent/launch/fixtures/record/loading-starts';
import announcements from './record/announcements';
import aroundUpdater from './record/around-updater';
import program from './record/program';
import quit from './record/quit';
import shutdown from './record/shutdown';
import state from './record/state';
import updater from './record/updater';
import windows from './record/windows';
import '../../agent/launch/fixtures/record/loading-ends';

export default { ...state, ...windows, ...announcements, ...aroundUpdater, ...updater, ...quit, ...shutdown, ...program };
