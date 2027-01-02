// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
// First, as in ../record.ts: some originals read `window` while they load, and React the page.
import '../record/first';
import '../../../../../../hooks/fixtures/record/page';
import { adjacentSwimlane } from '../../../../../../../../src/renderer/components/dialogs/task-detail/adjacent-swimlane';
import { lane } from '../record/small';
import artifactsButton from './record/artifacts-button';
import designer from './record/designer';

const on = (board: string, ...names: string[]) => names.map((name, position) => lane(`${board}-${name}`, position, { board_id: board }));
const boards = [...on('work', 'todo', 'planning', 'review'), ...on('bugs', 'todo', 'reproduce')];

export default {
  ...artifactsButton,
  ...designer,
  // Two boards count their places from nought each, so without the board a key would jump to a neighbor of another one.
  'adjacent-swimlane': {
    call: (from: string, side: 'left' | 'right') => adjacentSwimlane(boards, from, side)?.id ?? null,
    inputs: boards.flatMap(({ id }): [string, 'left' | 'right'][] => [[id, 'left'], [id, 'right']]),
  },
  'two-boards': { call: () => boards, inputs: [[]] },
};
