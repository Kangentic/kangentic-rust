import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { HexColorPicker } from 'react-colorful';

interface Control {
  'aria-label': string;
  onMove: (to: { left: number; top: number }) => void;
  onKey: (by: { left: number; top: number }) => void;
}

/** Draws the library's picker, and gives its markup with what its two controls would be told. */
function drawn(color: string, onChange?: (hex: string) => void) {
  const controls: Control[] = [];
  const real = React.createElement;
  const watched = (...all: Parameters<typeof real>) => {
    const properties = all[1] as Control | null;
    if (properties?.onMove) controls.push(properties);
    return real(...all);
  };
  Object.assign(React, { createElement: watched });
  try {
    return { markup: renderToStaticMarkup(real(HexColorPicker, { color, onChange })), controls };
  } finally {
    Object.assign(React, { createElement: real });
  }
}

/** The color the picker tells when it shows `color` and one of its controls is moved, or nothing. */
const changed = (color: string, label: string, how: 'onMove' | 'onKey', left: number, top: number): string | null => {
  let told: string | null = null;
  const control = drawn(color, (hex) => { told = hex; }).controls.find((one) => one['aria-label'] === label);
  if (!control) throw new Error(`no control ${label}`);
  control[how]({ left, top });
  return told;
};

/** The color of the pointer in the square, the hue, the saturation and the brightness. */
const shown = (color: string): string[] => {
  const { markup } = drawn(color);
  const [, saturation, brightness] = /Saturation (\S+)%, Brightness (\S+)%/.exec(markup) ?? [];
  const [, hue] = /aria-label="Hue" aria-valuenow="([^"]+)"/.exec(markup) ?? [];
  const [, pointer] = /saturation-pointer.*?background-color:([^"]+)"/.exec(markup) ?? [];
  return [pointer, hue, saturation, brightness];
};

/** The same numbers in every run. */
let state = 20_251_228;
const below = (limit: number): number => {
  state = (Math.imul(state, 1_103_515_245) + 12_345) >>> 0;
  return Math.floor((state / 2 ** 32) * limit);
};
const pick = <Item>(items: Item[]): Item => items[below(items.length)];
const hex = (): string => `#${below(0x1000000).toString(16).padStart(6, '0')}`;
const text = (): string => Array.from({ length: below(10) }, () => pick([...'0123456789abcdefABCDEF#xX+- gz.é'])).join('');

/** Colors of all sixths, greys, short ones, ones with an opacity, and texts that are none. */
const COLORS = [
  '#000000', '#ffffff', '#808080', '#010101', '#fefefe', '#ff0000', '#ffff00', '#00ff00', '#00ffff', '#0000ff', '#ff00ff', '#ff0001', '#ff8000',
  '#80ff00', '#00ff80', '#0080ff', '#8000ff', '#ff0080', '#3b82f6', '#EF4444', 'ef4444', '#abc', 'abc', '#abcd', '#12345678', '#1234567', '#12345',
  '000', '#', '', '#ab', 'red', '#gggggg', '#12zz34', '# 1 2 3', '#-1-2-3', '#+1+2+3', '#0x0x0x', '#0X1', '##ff0000', '😀😀😀', '#é00000', 'abcd😀', 'ab😀',
];

/** A long run: PORT_SAMPLES=50000 node scripts/port-record.mjs crates/libraries/color-picker/fixtures/record.ts, then the tests, then without it. */
const SAMPLES = Number(process.env.PORT_SAMPLES ?? 250);
const STEPS = [[-0.05, 0], [0.05, 0], [0, -0.05], [0, 0.05]];

export default {
  shown: { call: shown, inputs: [...COLORS, ...Array.from({ length: SAMPLES }, (_, index) => (index % 3 === 0 ? text() : hex()))].map((color) => [color]) },
  changed: {
    call: changed,
    inputs: [
      ...COLORS.flatMap((color) => ['Color', 'Hue'].flatMap((label) => [
        ...STEPS.map(([left, top]) => [color, label, 'onKey', left, top]),
        ...[[0, 0], [1, 1], [0.5, 0.25]].map(([left, top]) => [color, label, 'onMove', left, top]),
      ])),
      // A hair from the place it is at, which is the same color. A full opacity is as none and says nothing. Another one is told.
      ...['#ff0000', '#ff0000ff', '#f00f', '#ff000080', '#f008'].map((color) => [color, 'Color', 'onMove', 1, 0.001]),
      ...Array.from({ length: SAMPLES }, (_, index) => {
        const color = index % 5 === 0 ? text() : hex();
        const label = pick(['Color', 'Hue']);
        return below(3) === 0 ? [color, label, 'onKey', ...pick(STEPS)] : [color, label, 'onMove', below(1001) / 1000, below(1001) / 1000];
      }),
    ] as Parameters<typeof changed>[],
  },
};
