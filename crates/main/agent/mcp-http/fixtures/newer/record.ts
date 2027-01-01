// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
import '../record/no-builtin-modules';
import { takeAwayDisk } from '../record/empty-disk';
import artifacts from '../record/artifacts';

takeAwayDisk();

export default artifacts;
