import pixelmatch from 'pixelmatch';

type Color = [number, number, number, number];
/** One picture, a color for each place, row after row. */
type Picture = Color[];

const hexOf = (picture: Picture): string => picture.map((color) => color.map((part) => part.toString(16).padStart(2, '0')).join('')).join('');
const bytesOf = (hex: string): Uint8Array => new Uint8Array(hex.length / 2).map((_, index) => Number.parseInt(hex.slice(index * 2, index * 2 + 2), 16));

/** The places the library marks, called as `pixel-diff.worker.ts` does. `leftOut` are the places only one picture covers. */
const changed = (first: string, second: string, width: number, height: number, leftOut: number[]): number[] => {
  const mask = new Uint8ClampedArray(width * height * 4);
  const ignoreMask = new Uint8Array(width * height);
  for (const place of leftOut) ignoreMask[place] = 1;
  const count = pixelmatch(bytesOf(first), bytesOf(second), mask, width, height, {
    threshold: 0.1, includeAA: false, diffMask: true, diffColor: [1, 2, 3], ignoreMask,
  });
  const places = Array.from({ length: width * height }, (_, place) => place).filter((place) => mask[place * 4 + 3] === 255);
  if (places.length !== count) throw new Error('the mask and the count disagree');
  return places;
};

/** The same numbers in every run. */
let state = 20_251_228;
const below = (limit: number): number => {
  state = (Math.imul(state, 1_103_515_245) + 12_345) >>> 0;
  return Math.floor((state / 2 ** 32) * limit);
};
const pick = <Item>(items: Item[]): Item => items[below(items.length)];
const near = (value: number, reach: number): number => Math.min(255, Math.max(0, value + below(reach * 2 + 1) - reach));

const anyColor = (): Color => [below(256), below(256), below(256), 255];
const seeThrough = (): Color => [below(256), below(256), below(256), pick([0, 1, 127, 128, 254, 255, below(256)])];
const dark = (): Color => [below(12), below(12), below(12), 255];
const filled = (count: number, color: () => Color): Picture => Array.from({ length: count }, color);

/** A disc with soft edges, as a browser draws it. Its place can lie between two pixels. */
const disc = (width: number, height: number, across: number, down: number, radius: number, ink: Color, paper: Color): Picture =>
  Array.from({ length: width * height }, (_, place) => {
    const distance = Math.hypot((place % width) + 0.5 - across, Math.floor(place / width) + 0.5 - down);
    const covered = Math.min(1, Math.max(0, radius - distance + 0.5));
    return ink.map((part, index) => Math.round(part * covered + paper[index] * (1 - covered))) as Color;
  });

type Pair = [Picture, Picture];
const kinds: ((width: number, height: number) => Pair)[] = [
  (width, height) => [filled(width * height, anyColor), filled(width * height, anyColor)],
  (width, height) => [filled(width * height, seeThrough), filled(width * height, seeThrough)],
  (width, height) => [filled(width * height, dark), filled(width * height, dark)],
  // Around the threshold, solid and not.
  ...[anyColor, seeThrough].map((color) => (width: number, height: number): Pair => {
    const first = filled(width * height, color);
    const reach = pick([4, 16, 40]);
    return [first, first.map(([red, green, blue, solid]) => [near(red, reach), near(green, reach), near(blue, reach), solid])];
  }),
  // Only how solid it is differs.
  (width, height) => {
    const first = filled(width * height, seeThrough);
    return [first, first.map(([red, green, blue]) => [red, green, blue, below(256)])];
  },
  // Few colors, so that many neighbors are equal.
  (width, height) => {
    const colors = [anyColor(), anyColor(), seeThrough()];
    return [filled(width * height, () => pick(colors)), filled(width * height, () => pick(colors))];
  },
  // White that is more or less solid, beside colors that are nearly white. Only how solid it is tells such pixels apart.
  // In the last ones that is as little as the colors differ.
  ...[0, 1, 2, 3, 4].map((kind) => (width: number, height: number): Pair => {
    const white = (): Color => [255, 255, 255, kind < 3 ? below(256) : near(200, 5)];
    const nearly = (): Color => [255 - below(9), 255 - below(9), 255 - below(9), pick([255, below(256)])];
    const colors = [white(), white(), nearly(), [255, 255, 255, 255] as Color];
    const first = filled(width * height, () => pick(colors));
    return [first, first.map((color) => (below(4) === 0 ? anyColor() : color))];
  }),
  // The same shape a part of a pixel further.
  ...[anyColor, seeThrough].map((color) => (width: number, height: number): Pair => {
    const [ink, paper] = [color(), color()];
    const [across, down, radius] = [below(width * 10) / 10, below(height * 10) / 10, 1 + below(width * 5) / 10];
    const step = pick([0.2, 0.5, 1, 2]);
    return [disc(width, height, across, down, radius, ink, paper), disc(width, height, across + step, down, radius, ink, paper)];
  }),
  // One pixel in a flat picture.
  (width, height) => {
    const paper = anyColor();
    const place = below(width * height);
    const first = filled(width * height, () => paper);
    return [first, first.map((color, index) => (index === place ? anyColor() : color))];
  },
  (width, height) => {
    const first = filled(width * height, seeThrough);
    return [first, first];
  },
];
const SIZES = [[1, 1], [1, 7], [7, 1], [2, 2], [2, 5], [3, 3], [8, 6], [12, 9], [12, 9], [12, 9]];

/**
 * A long run: PORT_SAMPLES=20000 node scripts/port-record.mjs crates/libraries/pixelmatch/fixtures/record.ts, then the tests of the crate,
 * then record without it, because only the small sample is committed.
 */
const SAMPLES = Number(process.env.PORT_SAMPLES ?? 220);

const sample = (index: number): Parameters<typeof changed> => {
  const [width, height] = pick(SIZES);
  const [first, second] = kinds[index % kinds.length](width, height);
  const leftOut = below(4) === 0 ? first.map((_, place) => place).filter(() => below(3) === 0) : [];
  return [hexOf(first), hexOf(second), width, height, leftOut];
};

/** Dark colors beside the threshold. The library reads their cube roots from a table, and an exact root would judge each of them otherwise. */
const BESIDE_THE_THRESHOLD: [number[], number[]][] = [
  [[4, 7, 10], [35, 8, 0]], [[0, 25, 0], [20, 32, 33]], [[29, 32, 49], [3, 15, 23]], [[10, 4, 18], [4, 21, 10]], [[11, 12, 10], [44, 8, 4]], [[9, 4, 10], [0, 25, 28]],
  [[40, 18, 21], [34, 40, 33]], [[43, 9, 26], [15, 8, 43]], [[25, 36, 51], [51, 37, 5]], [[35, 38, 7], [39, 38, 55]], [[43, 10, 43], [54, 31, 38]], [[42, 32, 51], [42, 10, 23]],
];
const solid = (colors: number[][]): string => hexOf(colors.map(([red, green, blue]) => [red, green, blue, 255]));

/** A ramp from black to white against one color: each step of the threshold, and each entry of the tables. */
const ramp = (part: (value: number) => Color, against: Color): Parameters<typeof changed> => {
  const values = Array.from({ length: 256 }, (_, value) => value);
  return [hexOf(values.map(part)), hexOf(values.map(() => against)), 256, 1, []];
};

/** A random one: how much less solid a white is has to count for half, or another neighbor is the darkest. */
const HALF_AS_SOLID: Parameters<typeof changed> = [
  'ffffff33ffffffffffffff33faf9fedefaf9fedefaf9fedeffffff39faf9fedeffffffffffffff33ffffff33ffffff33faf9fedefaf9fedeffffffffffffff39faf9fedefaf9fedefaf9fedefffffffffaf9fedeffffff33fffffffffffffffffaf9fedefaf9fedefaf9fedefffffffffffffffffaf9fedeffffffffffffff33fffffffffaf9fedefaf9fedeffffff39ffffff39faf9fedefaf9fedeffffff39faf9fedeffffff39ffffff39ffffff39ffffff33faf9fedefaf9fedeffffff39',
  'ffffff33ffffffffffffff33faf9fede99edb6ffe8942effffffff3963bf3affffffffffebeca5ffffffff33ffffff33dde885fffaf9fedeffffffff3293a3fffaf9fedefaf9fedefaf9fedefffffffffaf9fedeffffff33fc4b6ffffffffffffaf9fedefaf9fedefaf9fedefffffffffffffffffaf9fedeffffffffffffff33ffffffffa8091bfffaf9fedeffffff39ffffff39faf9fedefaf9fedeadaa77fffaf9fedeffffff39ffffff39cad299ffffffff33faf9fede2730a0ffffffff39',
  8, 6, [1, 2, 5, 7, 8, 10, 15, 18, 22, 28, 32, 35, 36, 38, 40, 44],
];

export default {
  changed: {
    call: changed,
    inputs: [
      ['', '', 0, 0, []],
      ramp((value) => [value, value, value, 255], [0, 0, 0, 255]),
      ramp((value) => [value, value, value, 255], [128, 128, 128, 255]),
      ramp((value) => [value, value, value, 255], [255, 255, 255, 255]),
      ramp((value) => [value, 0, 0, 255], [0, 0, 0, 255]),
      ramp((value) => [0, value, 0, 255], [0, 0, 0, 255]),
      ramp((value) => [0, 0, value, 255], [0, 0, 0, 255]),
      ramp((value) => [0, 0, 0, value], [0, 0, 0, 255]),
      ramp((value) => [255, 255, 255, value], [255, 255, 255, 0]),
      ...BESIDE_THE_THRESHOLD.map(([first, second]): Parameters<typeof changed> => [solid([first]), solid([second]), 1, 1, []]),
      HALF_AS_SOLID,
      ...Array.from({ length: SAMPLES }, (_, index) => sample(index)),
    ],
  },
};
