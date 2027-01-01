/** Which terminals are drawn, and which of them with WebGL. */
import { computeOccludedWindowIds, planTerminalVisibility, type TerminalVisibilityInput } from '../../../../../src/renderer/utils/terminal-visibility';
import { seeded } from '../../../../libraries/markdown/fixtures/record/random';

const random = seeded(91);
const plans = Array.from({ length: 300 }, (): [TerminalVisibilityInput] => [{
  boardLayerParked: random.below(4) === 0,
  windows: Array.from({ length: random.below(7) }, (_unused, index) => ({
    windowId: `window-${index}`,
    sessionId: random.below(6) === 0 ? null : `session-${random.below(6)}`,
    hasTerminal: random.below(5) > 0,
    state: random.pick(['normal', 'normal', 'maximized', 'snapped'] as never[]),
    zIndex: random.below(6),
    orderIndex: random.below(6),
    layer: random.pick(['board', 'command'] as const),
  })),
  panelSessionId: random.below(2) === 0 ? null : `session-${random.below(6)}`,
  webglBudget: random.below(5),
}]);

export default {
  'terminal-visibility': { call: (input: TerminalVisibilityInput) => ({ occluded: [...computeOccludedWindowIds(input.windows)], plan: planTerminalVisibility(input) }), inputs: plans },
};
