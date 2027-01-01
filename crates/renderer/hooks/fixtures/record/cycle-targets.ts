/** Which terminal is next, and which one is before. */
import * as cycle from '../../../../../src/renderer/utils/cycle-targets';
import { pairs } from '../../../utils/board/fixtures/record/helpers';
// Their inputs come from a seed that other entries of that file use too, so they are made there.
import { cycleEntries } from '../../../utils/board/fixtures/record/progress';

export default {
  'cycle-index': {
    call: cycle.cycleIndex,
    inputs: [0, 1, 2, 4].flatMap((length) => pairs([-1, 0, 1, 3, 4], [1, -1] as const).map(([current, direction]): [number, number, 1 | -1] => [length, current, direction])),
  },
  ...cycleEntries,
};
