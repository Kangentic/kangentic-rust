// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
import '../record/no-builtin-modules';
import { pictures } from '../record/artifacts';
import { designGuide } from '../record/design-guide';

export default { ...designGuide, ...pictures };
