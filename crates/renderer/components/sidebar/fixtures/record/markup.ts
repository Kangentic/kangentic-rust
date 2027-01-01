// What every walk of `examples/original/walks.ts` starts from, as the original draws it first.
import { createElement } from 'react';
import { drawn } from '../../../../../../scripts/port-record-page';
import { pieces } from '../../../dialogs/forms/fixtures/record/pieces';
import { DRAWS, fill, startOver, type Props } from '../../examples/original/draws';
import { walks } from '../../examples/original/walks';
import type { State } from '../../../../../../scripts/port-walk';

export const markup = (draw: string, props: Props, state: State): string[] => {
  startOver();
  fill(state);
  return pieces(drawn(createElement(DRAWS[draw], { props, tell: () => () => {} }))).map((piece) => piece.replace(/(DndDescribedBy-)\d+/, '$1N'));
};

/** What the walks start from. Many start from the same. */
export const starts = (takes: (draw: string) => boolean): [string, Props, State][] => [...new Map(walks.filter(({ draw }) => takes(draw)).map(({ draw, props = {}, state = {} }) => {
  const given: [string, Props, State] = [draw, props, state];
  return [JSON.stringify(given), given];
})).values()];

export default {
  // The sidebar looks otherwise since 0.74.0. `newer/record.ts` has it.
  markup: { call: markup, inputs: starts((draw) => draw !== 'sidebar'), now: '2026-11-02T09:10:00.000Z' },
};
