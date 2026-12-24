// Records the original's settings, kangentic.json, data folder and power hold rules.
import dataFolder from './record/data-folder';
import writeFailures from './record/write-failures';

export default { ...dataFolder, ...writeFailures };
