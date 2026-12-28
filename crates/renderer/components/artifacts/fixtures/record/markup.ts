// What each component draws first, in the walks of examples/original/walks.ts. tests/markup.rs draws the same.
import { drawn } from '../../../../../../scripts/port-record-page';
import { createElement } from 'react';
import type { Walk } from '../../../../../../scripts/port-walk';
import { DRAWS, NOW, fill, startOver } from '../../examples/original/draws';
import { walks } from '../../examples/original/walks';
import { pieces } from './pieces';

/** A prompt in another language draws nothing before that language has loaded. The port has it at once. */
const hasWords = ({ draw, props }: Walk) => draw !== 'language-restart' || props?.wordsIn === 'en';

type Drawing = Pick<Walk, 'draw' | 'props' | 'state'>;

export const markup = {
  markup: {
    call: ({ draw, props = {}, state = {} }: Drawing) => {
      startOver();
      fill(state);
      return pieces(drawn(createElement(DRAWS[draw], { props })));
    },
    inputs: walks.filter(hasWords).map(({ draw, props, state }): [Drawing] => [{ draw, ...(props ? { props } : {}), ...(state ? { state } : {}) }]),
    now: NOW,
  },
};
