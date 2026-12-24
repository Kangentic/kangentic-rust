// What each component draws first, in the walks of examples/original/walks.ts. tests/markup.rs draws the same.
import { drawn } from '../../../../scripts/port-record-page';
import { createElement } from 'react';
import type { Walk } from '../../../../scripts/port-walk';
import { DRAWS, NOW, fill, startOver } from '../../examples/original/draws';
import { walks } from '../../examples/original/walks';
import { pieces } from './pieces';

type Drawing = Pick<Walk, 'draw' | 'props' | 'state'>;

export const markup = {
  markup: {
    call: ({ draw, props = {}, state = {} }: Drawing) => {
      startOver();
      fill(state);
      return pieces(drawn(createElement(DRAWS[draw], { props })));
    },
    inputs: walks.map(({ draw, props, state }): [Drawing] => [{ draw, ...(props ? { props } : {}), ...(state ? { state } : {}) }]),
    now: NOW,
  },
};
