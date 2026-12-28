// How Recharts uncovers a new line. `crates/libraries/charts` records the rest of what it works out, and
// `fixtures/drawn/charts.json` has what a browser draws of it.
import { createElement, type ComponentType } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { AreaRevealShape } from '../../../../../../node_modules/recharts/es6/cartesian/AreaRevealShape.js';

/** The left edge, the width and the height of the part of a new line that shows. */
function uncovered(places: number[][], ground: number, strokeWidth: number, progress: number) {
  const points = places.map(([x, y]) => ({ x, y }));
  const drawn = renderToStaticMarkup(createElement(AreaRevealShape as never as ComponentType<object>, {
    points, baseLine: ground, strokeWidth, stroke: '#000', animationElapsedTime: progress, isAnimating: true, isEntrance: true,
  }));
  const rect = /<rect ([^>]*)>/.exec(drawn)?.[1];
  return rect === undefined ? null : ['x', 'width', 'height'].map((name) => Number(new RegExp(`(?:^| )${name}="([^"]*)"`).exec(rect)?.[1]));
}

export const charts = {
  'chart-uncovered': {
    call: uncovered,
    inputs: ([[[0, 4], [30, 12.7], [60, 2]], [[52, 150], [400, 6]], [[3, 40]], []] as number[][][]).flatMap((places) => [2, 1.5].flatMap((width) =>
      [[28, 0], [28, 0.4], [28.6, 0.9], [150, 0.25]].map(([ground, progress]): [number[][], number, number, number] => [places, ground, width, progress]))),
  },
};
