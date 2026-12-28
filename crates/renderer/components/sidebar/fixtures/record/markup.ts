// What every walk of `examples/original/walks.ts` starts from, as the original draws it first.
import { createElement } from 'react';
import { drawn } from '../../../../../../scripts/port-record-page';
import { pieces } from '../../../dialogs/forms/fixtures/record/pieces';
import { DRAWS, fill, startOver, type Props } from '../../examples/original/draws';
import { walks } from '../../examples/original/walks';
import type { State } from '../../../../../../scripts/port-walk';

const markup = (draw: string, props: Props, state: State): string[] => {
  startOver();
  fill(state);
  return pieces(drawn(createElement(DRAWS[draw], { props, tell: () => () => {} }))).map((piece) => piece.replace(/(DndDescribedBy-)\d+/, '$1N'));
};

// Many walks start from the same.
const inputs = new Map(walks.map(({ draw, props = {}, state = {} }) => {
  const given: [string, Props, State] = [draw, props, state];
  return [JSON.stringify(given), given];
}));

export default {
  markup: { call: markup, inputs: [...inputs.values()], now: '2026-11-02T09:10:00.000Z' },
};
