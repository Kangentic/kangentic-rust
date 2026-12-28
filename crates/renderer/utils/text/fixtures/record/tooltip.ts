import './page';
import * as tooltip from '../../../../../../src/renderer/utils/tooltip';
import { FitAddon } from '../../../../../../src/renderer/addons/fit-addon';
import { planLinkActions } from '../../../../../../src/renderer/utils/link-open';
import { seeded } from './random';

const viewports = [{ width: 1000, height: 800 }, { width: 200, height: 60 }];
const sizes = [{ width: 120, height: 24 }, { width: 400, height: 90 }];
const anchors = [[0, 0, 20, 30], [500, 400, 420, 33], [990, 790, 799, 10], [10, 40, 64, 48], [500, 39, 60, 3.5], [500, 40, 60, 0], [820, 300, 316, 52]]
  .map(([left, top, bottom, width]) => ({ left, top, bottom, width }));
const placements = viewports.flatMap((viewport) => sizes.flatMap((size) => anchors.flatMap((anchor) =>
  [undefined, 'right' as const].map((preferred) => [anchor, size, viewport, preferred]))));

type SlotStep = ['claim', number] | ['release', number, boolean] | ['wait', number];
/** Tips that forget themselves when another takes their place, as the component's do. */
function driveSlot(steps: SlotStep[]) {
  tooltip.resetTipStateForTests();
  const log: string[] = [];
  let now = 5000;
  const closers = [0, 1, 2].map((tip) => {
    // The third forgets nothing, so it is still the tip on screen when the next one asks.
    const close = (): void => { log.push(`close ${tip}`); if (tip < 2) tooltip.releaseTip(close, true, now); };
    return close;
  });
  return steps.map((step) => {
    log.length = 0;
    if (step[0] === 'claim') tooltip.claimTip(closers[step[1]]);
    else if (step[0] === 'release') tooltip.releaseTip(closers[step[1]], step[2], now);
    else now += step[1];
    return { closed: [...log], warm: tooltip.isTipWarm(now) };
  });
}
const random = seeded(61);
const slotScripts = Array.from({ length: 40 }, (): [SlotStep[]] => [Array.from({ length: 12 }, (): SlotStep => {
  const kind = random.below(5);
  if (kind < 2) return ['claim', random.below(3)];
  if (kind < 4) return ['release', random.below(3), random.below(2) === 0];
  return ['wait', random.pick([0, 1, 150, 299, 300, 301])];
})]);

interface Measured {
  hasElement: boolean;
  cell: { width: number; height: number } | null;
  styles: Record<string, string>;
  viewport: { offsetWidth: number; clientWidth: number } | null;
}
function fitOf(measured: Measured): FitAddon {
  const parentElement = { parent: true };
  const element = { parentElement, querySelector: () => measured.viewport };
  Object.assign(globalThis, {
    getComputedStyle: (of: unknown) => ({ getPropertyValue: (name: string) => measured.styles[of === parentElement ? name : `inner-${name}`] ?? '' }),
  });
  const addon = new FitAddon();
  addon.activate({ element: measured.hasElement ? element : undefined, dimensions: measured.cell ? { css: { cell: measured.cell } } : undefined } as never);
  return addon;
}
const box = (width: string, height: string, padding = '0px') => ({
  width, height, 'inner-padding-top': padding, 'inner-padding-bottom': padding, 'inner-padding-left': padding, 'inner-padding-right': padding,
});
const cell = { width: 8, height: 16 };
const viewport = { offsetWidth: 800, clientWidth: 792 };
const measurements: Measured[] = [
  { hasElement: true, cell, styles: box('800px', '600px'), viewport },
  { hasElement: false, cell, styles: box('800px', '600px'), viewport },
  { hasElement: true, cell: null, styles: box('800px', '600px'), viewport },
  { hasElement: true, cell: { width: 0, height: 16 }, styles: box('800px', '600px'), viewport },
  { hasElement: true, cell: { width: 8, height: 0 }, styles: box('800px', '600px'), viewport },
  { hasElement: true, cell, styles: box('0px', '600px'), viewport },
  { hasElement: true, cell, styles: box('800px', '0.9px'), viewport },
  { hasElement: true, cell, styles: box('auto', '600px'), viewport },
  { hasElement: true, cell, styles: box('-5px', '600px'), viewport },
  { hasElement: true, cell, styles: box('800px', '600px', 'auto'), viewport },
  { hasElement: true, cell, styles: box('800px', '600px', ''), viewport },
  { hasElement: true, cell, styles: box('800.9px', '601.7px', '4.9px'), viewport },
  { hasElement: true, cell, styles: box('10px', '9px', '20px'), viewport },
  { hasElement: true, cell, styles: box('800px', '600px'), viewport: null },
  { hasElement: true, cell, styles: box('800px', '600px'), viewport: { offsetWidth: 0, clientWidth: 0 } },
  { hasElement: true, cell, styles: box('800px', '600px'), viewport: { offsetWidth: 790, clientWidth: 800 } },
  { hasElement: true, cell: { width: 7.8125, height: 17.6 }, styles: box('1237px', '911px', '2px'), viewport: { offsetWidth: 1235, clientWidth: 1220 } },
];
const grids = [[80, 24], [120, 40], [0, 24], [80, 0], [2000, 24], [99, 37]];
const cells = [{ width: 8, height: 16 }, { width: 0, height: 16 }, { width: 8, height: -1 }, { width: 9.6, height: 21.5 }, { width: 5000, height: 5000 }];

const modifiers = Array.from({ length: 16 }, (_unused, bits) => ({
  ctrlKey: (bits & 1) !== 0, metaKey: (bits & 2) !== 0, altKey: (bits & 4) !== 0, shiftKey: (bits & 8) !== 0,
}));

export default {
  'place-tip': { call: tooltip.placeTip, inputs: placements },
  'repeats-trigger-name': {
    call: tooltip.repeatsTriggerName,
    inputs: [['Usage', 'usage'], [' Open  the\u00a0board\n', 'open the board'], ['Open', undefined], ['', ''], ['ΟΔΟΣ', 'οδος'], ['a\u0085b', 'a b'], ['Open', 'Close']],
  },
  'tip-description': {
    call: (label: string, readLabel: boolean, combo: string, detail?: string) => tooltip.tipDescription({ label, readLabel, combo, detail }),
    inputs: ['', 'Open'].flatMap((label) => [true, false].flatMap((read) => ['', 'Ctrl+P'].flatMap((combo) => [undefined, '', 'More'].map((detail) => [label, read, combo, detail])))),
  },
  'tip-label': {
    call: (disabled?: boolean, disabledReason?: string | null, tip?: string) =>
      [tooltip.showsDisabledReason(disabled, disabledReason), tooltip.tipLabel({ disabled, disabledReason, tip })],
    inputs: [true, false].flatMap((disabled) => [undefined, null, '', 'Why'].flatMap((reason) => [undefined, 'Tip'].map((tip) => [disabled, reason, tip]))),
  },
  'tooltip-constants': { call: () => Object.fromEntries(Object.entries(tooltip).filter(([name]) => /^[A-Z_]+$/.test(name)).sort(([left], [right]) => (left < right ? -1 : 1))), inputs: [[]] },
  'tip-slot': { call: driveSlot, inputs: slotScripts },
  'fit-dimensions': { call: (measured: Measured) => [fitOf(measured).describeProposedDimensions(), fitOf(measured).measureCell()], inputs: measurements.map((measured) => [measured]) },
  'fit-font-size': {
    call: (measured: Measured, cols: number, rows: number, size: number) => fitOf(measured).proposeFontSizeForGrid(cols, rows, size),
    inputs: measurements.flatMap((measured) => grids.flatMap(([cols, rows]) => [12, 13.5, 0].map((size) => [measured, cols, rows, size]))),
  },
  'fit-dimensions-for-cell': {
    call: (measured: Measured, size: { width: number; height: number }) => fitOf(measured).proposeDimensionsForCell(size),
    inputs: measurements.flatMap((measured) => cells.map((size) => [measured, size])),
  },
  'plan-link-actions': {
    call: (clickOpens: 'default' | 'kangentic', available: boolean, isMac: boolean) => {
      const plan = planLinkActions(clickOpens, available, isMac);
      return { actions: plan.actions, targets: modifiers.map((click) => plan.targetFor(click)) };
    },
    inputs: (['default', 'kangentic'] as const).flatMap((opens) => [true, false].flatMap((available) => [true, false].map((isMac) => [opens, available, isMac]))),
  },
};
