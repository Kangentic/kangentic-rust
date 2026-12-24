// Records the tools agents call, in a made-up app. One file under `record/` for each kind.
import './record/no-builtin-modules';
import { takeAwayDisk } from './record/empty-disk';
import basics from './record/basics';
import diagnostics from './record/diagnostics';
import registration from './record/registration';
import tasks from './record/tasks';
import tools from './record/tools';

takeAwayDisk();

export default { ...basics, ...diagnostics, ...registration, ...tasks, ...tools };
