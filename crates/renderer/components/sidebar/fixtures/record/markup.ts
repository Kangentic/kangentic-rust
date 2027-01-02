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
export const starts = (takes: (draw: string, props: Props) => boolean): [string, Props, State][] => [...new Map(walks.filter(({ draw, props = {} }) => takes(draw, props)).map(({ draw, props = {}, state = {} }) => {
  const given: [string, Props, State] = [draw, props, state];
  return [JSON.stringify(given), given];
})).values()];

/** Starts on the table of all columns: the table alone, or the Column Manager with no column asked for, or one that is gone. */
export const startsOnAllColumns = (draw: string, props: Props) => draw === 'columnsOverview' || (draw === 'boardManager' && [null, 'gone'].includes(props.initialColumnId as string | null));

export default {
  // The sidebar and the table of all columns look otherwise since 0.74.0. `newer/record.ts` has them.
  markup: { call: markup, inputs: starts((draw, props) => draw !== 'sidebar' && !startsOnAllColumns(draw, props)), now: '2026-11-02T09:10:00.000Z' },
};
