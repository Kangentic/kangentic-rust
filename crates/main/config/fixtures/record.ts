// Records the original's settings, kangentic.json, data folder and power hold rules.
import boardDatabase from './record/board-database';
import boardFiles from './record/board-files';
import boardManager from './record/board-manager';
import dataFolder from './record/data-folder';
import pausedTasks from './record/paused-tasks';
import platform from './record/platform';
import settings from './record/settings';
import writeFailures from './record/write-failures';

export default { ...boardDatabase, ...boardFiles, ...boardManager, ...dataFolder, ...pausedTasks, ...platform, ...settings, ...writeFailures };
