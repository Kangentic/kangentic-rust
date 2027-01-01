// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
// The first two in the order of ../record.ts, which says why.
import '../../../components/dialogs/task-detail/window/fixtures/record/first';
import '../../../../../scripts/port-record-page';
import { openViewRecordings } from '../record/whole-window';

// The window asks whether what has the focus is one. Nothing in these scenes is. In ../record.ts another part brings it.
(globalThis as { HTMLElement?: unknown }).HTMLElement ??= class {};

export default openViewRecordings;
