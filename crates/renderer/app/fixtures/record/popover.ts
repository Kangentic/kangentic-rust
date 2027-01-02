// Where a popover goes: what it writes to its own style, in its order, and the side it says it is on.
import { endings, replaceGlobals } from '../../../hooks/fixtures/record/page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import { usePopoverPosition } from '../../../../../src/renderer/hooks/usePopoverPosition';

export interface Place { trigger: [left: number, top: number, width: number, height: number]; popover: [width: number, height: number]; window: [width: number, height: number]; layout?: [width: number, height: number] }
export type Options = Parameters<typeof usePopoverPosition>[3];

export function placed(options: Options, place: Place): unknown {
  const log: unknown[] = [];
  const [left, top, width, height] = place.trigger;
  const [layoutWidth, layoutHeight] = place.layout ?? place.window;
  const style = new Proxy({ setProperty: (name: string, value: string) => { log.push([name, value]); } }, {
    set: (_target, name, value) => { log.push([String(name).replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`), value]); return true; },
  });
  const popover = { style, get offsetWidth() { log.push('measured'); return place.popover[0]; }, offsetHeight: place.popover[1] };
  const trigger = { getBoundingClientRect: () => ({ left, top, width, height, right: left + width, bottom: top + height }) };
  replaceGlobals({ innerWidth: place.window[0], innerHeight: place.window[1], document: { documentElement: { clientWidth: layoutWidth, clientHeight: layoutHeight } } });
  try {
    const refs = [{ current: trigger as never }, { current: popover as never }] as const;
    const mounted = mount(() => usePopoverPosition(refs[0], refs[1], true, options), {});
    mounted.update({});
    return { log, placement: mounted.result().placement };
  } finally {
    for (const end of endings.splice(0)) end();
  }
}

export const places: Place[] = [
  { trigger: [100, 100, 80, 24], popover: [200, 300], window: [1280, 800] },
  { trigger: [1100, 100, 80, 24], popover: [200, 300], window: [1280, 800] },
  { trigger: [1100.5, 700.25, 80.5, 24], popover: [200, 300], window: [1280, 800], layout: [1265, 785] },
  { trigger: [100, 700, 80, 24], popover: [200, 300], window: [1280, 800] },
  // Exactly the room there is, and one more.
  { trigger: [600, 400, 80, 24], popover: [664, 368], window: [1280, 800] },
  { trigger: [600, 400, 80, 24], popover: [673, 369], window: [1280, 800] },
  { trigger: [600, 400, 80, 24], popover: [672, 392], window: [1280, 800] },
  // Too high on both sides.
  { trigger: [100, 300, 80, 24], popover: [200, 900], window: [1280, 800] },
  { trigger: [100, 500, 80, 24], popover: [200, 900], window: [1280, 800] },
  // Too wide on both sides, and in the middle of the window.
  { trigger: [300, 10, 40, 24], popover: [700, 100], window: [640, 480] },
  { trigger: [300, 4, 40, 470], popover: [700, 100], window: [640, 480] },
  { trigger: [280, 200, 80, 24], popover: [500, 100], window: [640, 480] },
  { trigger: [0, 0, 640, 480], popover: [100, 100], window: [640, 480] },
  { trigger: [-20, -30, 10, 10], popover: [100, 100], window: [640, 480] },
];
const dropdown: Options = { mode: 'dropdown' };
/** The flyout in the window is in `newer/record.ts`: 0.74.0 took `strategy` for a dropdown alone. */
export const fixedFlyouts: Options[] = [{ mode: 'flyout', viewportPadding: 20, strategy: 'fixed', matchTriggerWidth: true }, { mode: 'flyout', strategy: 'fixed' }];
const options: Options[] = [
  dropdown, { ...dropdown, strategy: 'fixed' }, { ...dropdown, preferRight: true, preferVertical: 'above' }, { ...dropdown, preferRight: false, matchTriggerWidth: true, strategy: 'fixed' },
  { ...dropdown, preferRight: true, preferVertical: 'above', strategy: 'fixed', viewportPadding: 0 }, { mode: 'flyout' },
  { mode: 'flyout', viewportPadding: 20, matchTriggerWidth: true },
];

export default { 'popover-position': { call: placed, inputs: options.flatMap((option) => places.map((place): [Options, Place] => [option, place])) } };
