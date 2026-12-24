// Records the original's settings, kangentic.json, data folder and power hold rules.
import dataFolder from './record/data-folder';
import settings from './record/settings';
import writeFailures from './record/write-failures';

export default { ...dataFolder, ...settings, ...writeFailures };
