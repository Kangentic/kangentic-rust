// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
// The first two in the order of ../record.ts, which says why.
import '../../../components/dialogs/task-detail/window/fixtures/record/first';
import '../../../../../scripts/port-record-page';
import { finishedRecordings, openViewRecordings } from '../record/whole-window';
import { open, opened, playBridges, world } from '../record/bridges';
import type { Step } from '../../../hooks/fixtures/record/page';

// The window asks whether what has the focus is one. Nothing in these scenes is. In ../record.ts another part brings it.
(globalThis as { HTMLElement?: unknown }).HTMLElement ??= class {};

const asked = (id: string): Step => ['board asked', id];
const late: Step = ['answer', 'tasks.listArchived', { archived: [{ id: 'older', archived: true }] }];
const scenes: [ReturnType<typeof world>, Step[]][] = [
  // A click on a card, and once more while its window is up.
  [world(), [['mount'], asked('a'), ...open('a'), asked('a'), ...open('b'), asked('old')]],
  // A window that comes back with its project asks for no board.
  [world(), [...opened, ['detail', null], ['detail', 'b']]],
  // The task is not loaded yet, so the board comes up with the window.
  [world(), [['mount'], asked('older'), ['push', 'taskDetailOwnership.onOpenHere', 'p', 'older', 'board'], late]],
  // Another task was asked for meanwhile.
  [world(), [['mount'], asked('gone'), ...open('a')]],
];

export default {
  ...openViewRecordings,
  ...finishedRecordings,
  'board-bridges': { call: playBridges, inputs: scenes },
};
