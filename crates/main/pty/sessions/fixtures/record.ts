import '../../../activity-engine/tracking/fixtures/record/no-builtin-modules';
import { recordings as launches } from './recordings/launches';
import { recordings as manager } from './recordings/manager';
import { recordings as outputs } from './recordings/outputs';
import { recordings as reaps } from './recordings/reaps';
import { recordings as rows } from './recordings/rows';
import { recordings as typing } from './recordings/typing';

export default { ...typing, ...rows, ...outputs, ...launches, ...reaps, ...manager };
