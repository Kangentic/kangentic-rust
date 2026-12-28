// The comparison of two pictures: the size it is done at, and the original's own worker on made-up pictures.
import { setPage, type Bitmap } from './worker-page';
import { pixelDiffCanvas } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/pixel-diff-canvas';
import '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/pixel-diff.worker';

type Size = [width: number, height: number];
type Color = [red: number, green: number, blue: number, solid: number];
type Paint = (column: number, row: number) => Color;
/** Its size, and its bytes in base64. */
type Picture = [width: number, height: number, bytes: string];

/** The same numbers in every run. */
const numbers = (seed: number) => () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 2 ** 32; };
const picture = ([width, height]: Size, paint: Paint): Picture => {
  const bytes = Array.from({ length: height }, (_, row) => Array.from({ length: width }, (_, column) => paint(column, row))).flat(2);
  return [width, height, Buffer.from(Uint8ClampedArray.from(bytes)).toString('base64')];
};
const noise = (seed: number, isSolid: boolean): Paint => { const next = numbers(seed); return () => [next() * 256, next() * 256, next() * 256, isSolid ? 255 : [0, 255, next() * 256][Math.floor(next() * 3)]]; };
/** Close to another picture: each part of a pixel up to `far` away from it. */
const near = (paint: Paint, far: number, seed: number): Paint => { const next = numbers(seed); return (column, row) => paint(column, row).map((part, index) => (index === 3 ? part : part + (next() - 0.5) * 2 * far)) as Color; };
const flat = (color: Color): Paint => () => color;
const slope: Paint = (column, row) => [column * 12, row * 17, (column + row) * 7, 255];
const fading: Paint = (column, row) => [200, 40 + row * 5, 60, column * 13];
/** A disc with a smoothed edge, on white or on nothing. */
const disc = (across: number, down: number, radius: number, color: number[], isOnNothing = false): Paint => (column, row) => {
  const share = Math.min(1, Math.max(0, radius + 0.5 - Math.hypot(column - across, row - down)));
  if (isOnNothing) return [color[0], color[1], color[2], share * 255];
  return [...color.map((part) => 255 + (part - 255) * share), 255] as unknown as Color;
};
/** Slanted lines, smoothed, as letters have them. */
const lines = (shift: number): Paint => (column, row) => { const dark = Math.max(0, 1 - Math.abs(((column + row * 0.4 + shift) % 7) - 3)); return [255 - dark * 235, 255 - dark * 225, 255 - dark * 215, 255]; };

const size: Size = [20, 14];
const pairs: [Picture, Picture][] = [
  [picture(size, slope), picture(size, slope)],
  [picture(size, noise(1, true)), picture(size, noise(2, true))],
  [picture(size, noise(3, false)), picture(size, noise(4, false))],
  ...[4, 10, 20, 40, 80].flatMap((far): [Picture, Picture][] => [
    [picture(size, near(slope, far, far)), picture(size, slope)],
    [picture(size, near(noise(far, true), far, far + 1)), picture(size, noise(far, true))],
    [picture(size, near(fading, far, far + 2)), picture(size, fading)],
  ]),
  [picture(size, disc(9, 6, 4.5, [20, 60, 160])), picture(size, disc(9.4, 6, 4.5, [20, 60, 160]))],
  [picture(size, disc(9, 6, 4.5, [20, 60, 160])), picture(size, disc(11, 7, 4.5, [20, 60, 160]))],
  [picture(size, disc(9, 6, 4.5, [20, 60, 160])), picture(size, disc(9, 6, 4.5, [220, 60, 60]))],
  [picture(size, disc(9, 6, 4.5, [20, 60, 160], true)), picture(size, disc(9.5, 6.5, 4.5, [20, 60, 160], true))],
  [picture(size, disc(0, 0, 6, [20, 60, 160])), picture(size, disc(0.5, 0, 6, [20, 60, 160]))],
  ...[0.3, 0.5, 1, 2].map((shift): [Picture, Picture] => [picture(size, lines(0)), picture(size, lines(shift))]),
  [picture(size, flat([0, 0, 0, 0])), picture(size, flat([255, 255, 255, 0]))],
  [picture(size, flat([0, 0, 0, 1])), picture(size, flat([255, 255, 255, 1]))],
  [picture(size, flat([0, 0, 0, 0])), picture(size, flat([9, 9, 9, 255]))],
  // One is taller, one is wider, both, and neither covers the corner.
  [picture([20, 9], slope), picture(size, slope)],
  [picture(size, lines(0)), picture([13, 14], lines(0.4))],
  [picture([20, 6], noise(5, false)), picture([8, 14], noise(6, false))],
  [picture([12, 5], slope), picture([5, 12], slope)],
  ...([[1, 1], [2, 1], [1, 2], [2, 2], [3, 3]] as Size[]).map((small): [Picture, Picture] => [picture(small, noise(7, true)), picture(small, noise(8, true))]),
];

const bitmap = ([width, height, bytes]: Picture): Bitmap => ({ width, height, data: Uint8ClampedArray.from(Buffer.from(bytes, 'base64')), close: () => {} });
interface Worker { onmessage(event: { data: unknown }): void; postMessage: (response: { maskUrl: string }) => void }

export default {
  'pixel-diff-canvas': {
    call: (before: Size, after: Size, isScalable: boolean) => pixelDiffCanvas({ width: before[0], height: before[1] }, { width: after[0], height: after[1] }, isScalable),
    inputs: [
      [[100, 50], [80, 70], false], [[8, 8], [8, 8], false], [[64, 64], [64, 64], true], [[32, 32], [32, 32], true], [[100, 40], [60, 20], true], [[20, 30], [40, 100], true],
      [[1025, 10], [10, 10], true], [[2000, 1000], [1500, 800], true], [[1024, 10], [10, 10], true], [[512, 10], [10, 513], true], [[0.5, 0.25], [1, 1], true],
      [[4096, 4096], [4096, 4096], false], [[4097, 4096], [10, 10], false], [[4096, 4097], [10, 10], false], [[4097, 1], [1, 4096], false], [[4096, 1], [1, 4096], false], [[5000, 5000], [5000, 5000], true],
    ] as [Size, Size, boolean][],
  },
  'pixel-diff': {
    call: async (before: Picture, after: Picture, color: [number, number, number]) => {
      setPage();
      const worker = globalThis as unknown as Worker;
      const [width, height] = [Math.max(before[0], after[0]), Math.max(before[1], after[1])];
      const response = await new Promise<{ maskUrl: string }>((resolve) => {
        worker.postMessage = resolve;
        worker.onmessage({ data: { id: 1, before: bitmap(before), after: bitmap(after), width, height, color } });
      });
      const { maskUrl, ...counted } = response;
      if (!maskUrl) throw new Error(JSON.stringify(response));
      const mask = Buffer.from(maskUrl.split(',')[1], 'base64');
      const marked = [...color, 255].join();
      // A dot for a pixel nothing was painted on.
      const shown = (index: number) => { const pixel = [...mask.subarray(index * 4, index * 4 + 4)].join(); return pixel === marked ? '#' : pixel === '0,0,0,0' ? '.' : '?'; };
      return { ...counted, mask: Array.from({ length: height }, (_, row) => Array.from({ length: width }, (_, column) => shown(row * width + column)).join('')) };
    },
    inputs: pairs.map(([before, after], index) => [before, after, index % 2 ? [255, 0, 120] : [1, 200, 3]] as [Picture, Picture, [number, number, number]]),
  },
};
