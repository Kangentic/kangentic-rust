// Records the tools agents call, in a made-up app. One file under `record/` for each kind.
import './record/no-builtin-modules';
import { takeAwayDisk } from './record/empty-disk';
import artifacts from './record/artifacts';
import basics from './record/basics';
import browser from './record/browser';
import diagnostics from './record/diagnostics';
import registration from './record/registration';
import search from './record/search';
import steering from './record/steering';
import tasks from './record/tasks';
import tools from './record/tools';

takeAwayDisk();

export default { ...artifacts, ...basics, ...browser, ...diagnostics, ...registration, ...search, ...steering, ...tasks, ...tools };
