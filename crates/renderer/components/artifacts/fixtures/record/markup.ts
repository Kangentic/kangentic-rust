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

const recorded = (of: Walk[]) => ({
  call: ({ draw, props = {}, state = {} }: Drawing) => {
    startOver();
    fill(state);
    return pieces(drawn(createElement(DRAWS[draw], { props })));
  },
  inputs: of.filter(hasWords).map(({ draw, props, state }): [Drawing] => [{ draw, ...(props ? { props } : {}), ...(state ? { state } : {}) }]),
  now: NOW,
});

/** What looks different since 0.74.0, which `../newer` records: the canvas with the sign of its Designer, and the intro card that an Escape of the canvas finds. */
const isNewer = ({ draw }: Walk) => draw === 'view' || draw === 'intro';
export const markup = { markup: recorded(walks.filter((walk) => !isNewer(walk))) };
export const viewMarkup = recorded(walks.filter(isNewer));
