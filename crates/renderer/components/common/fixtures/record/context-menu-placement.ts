/** Where a menu opens that has to stay in the window. */
import { placeContextMenu } from '../../../../../../src/renderer/components/board/context-menu-placement';

export const contextMenuPlacement = {
  'context-menu-placement': {
    call: placeContextMenu,
    inputs: [[100, 100, 200, 300], [1190, 100, 200, 300], [100, 790, 200, 300], [100, 400, 200, 900], [-20, -20, 200, 300], [500, 500, 2000, 784], [500, 500, 200, 785]]
      .map(([x, y, width, height]) => [{ x, y }, { width, height }, { width: 1200, height: 800 }]).concat([[{ x: 5, y: 5 }, { width: 300, height: 300 }, { width: 100, height: 100 }]]),
  },
};
