/** Dragging a panel's edge. */
import { page, play, type Step } from './page';
import { startPanelDrag } from '../../../../../src/renderer/hooks/panel-drag';
import { clampSplitRatio, displayedSplitRatio, splitRatioFromPointer } from '../../../../../src/renderer/hooks/task-split-ratio';

const CSS_NAMES: Record<string, string> = { userSelect: 'user-select', cursor: 'cursor' };
const playPanel = (steps: Step[]) => play(steps, ({ note, send }) => {
  page.body = { style: new Proxy({}, { set: (_target, name, value) => { note('style', CSS_NAMES[String(name)], value); return true; } }) };
  return {
    press: (cursor: 'col-resize' | 'row-resize' | null) => startPanelDrag({ preventDefault: () => note('prevented') } as never, {
      ...(cursor === null ? {} : { cursor }),
      onMove: ({ clientX, clientY }) => note('moves', clientX, clientY),
      onRelease: () => note('released'),
    }),
    move: (clientX: number, clientY: number) => send('mousemove', { clientX, clientY }),
    up: () => send('mouseup', {}),
  };
});

export default {
  'panel-drag': {
    call: playPanel,
    inputs: ([
      [['press', 'col-resize'], ['move', 10, 20], ['move', 12, 25], ['up'], ['move', 1, 1], ['up']],
      [['press', 'row-resize'], ['up']],
      [['press', null], ['move', 3, 4], ['up'], ['press', 'row-resize'], ['move', 5, 6], ['up']],
      [['move', 1, 2], ['up']],
    ] as Step[][]).map((steps) => [steps]),
  },
  'clamp-split-ratio': { call: clampSplitRatio, inputs: [0, 0.2499, 0.25, 0.4, 0.5, 0.75, 0.7501, 3, -1].map((value) => [value]) },
  'split-ratio-from-pointer': { call: splitRatioFromPointer, inputs: [[500, 0, 1000], [350, 100, 500], [0, 100, 500], [900, 100, 500], [10, 0, 0], [10, 0, -20], [333, 0, 1000]] },
  'displayed-split-ratio': { call: displayedSplitRatio, inputs: [[false, 0.3, 0.6], [true, 0.3, 0.6], [true, 0.6, 0.6]] },

};
