/** Fingers on the canvas. `scripts/port-walk.ts` has only a mouse, so its steps here send their own events. */
import type { Step } from '../../../../../../scripts/port-walk';

/** Where a finger goes: so far from where it came down, or to the middle of an element. */
type Place = [x: number, y: number] | string;
type Phase = 'touchstart' | 'touchmove' | 'touchend' | 'touchcancel';

const middleOf = (selector: string) => {
  const element = document.querySelector(selector);
  if (!element) throw new Error(`there is no ${selector}`);
  const { x, y, width, height } = element.getBoundingClientRect();
  return { element, x: x + width / 2, y: y + height / 2 };
};

/** The original's library listens to fingers only on a computer that says it has a touch screen. */
const haveTouchScreen = () => {
  if (navigator.maxTouchPoints === 0) Object.defineProperty(navigator, 'maxTouchPoints', { value: 5, configurable: true });
};

/** The fingers of one walk. */
export function fingers() {
  haveTouchScreen();
  const held = new Map<number, { touch: Touch; startX: number; startY: number }>();
  const tell = (phase: Phase, changed: Touch[]) => {
    const touches = [...held.values()].map(({ touch }) => touch);
    // Each element that took a finger hears of its own, wherever they are now.
    for (const target of new Set(changed.map((touch) => touch.target))) {
      const own = (touch: Touch) => touch.target === target;
      target.dispatchEvent(new TouchEvent(phase, {
        touches, targetTouches: touches.filter(own), changedTouches: changed.filter(own), bubbles: true, cancelable: true, view: window,
      }));
    }
  };
  /** Hidden from JSON, so the stage gets only what the step says of itself. The body takes no focus. */
  const step = (touch: object, does: () => void): Step => Object.defineProperty({ touch } as unknown as { focus: string }, 'focus', {
    enumerable: false,
    get: () => {
      does();
      return 'css:body';
    },
  });
  return {
    /** All of these come down at one moment, so many pixels from the middle of what they touch. */
    down: (places: Record<number, [on: string, x: number, y: number]>) => step({ down: places }, () => {
      const changed = Object.entries(places).map(([finger, [on, x, y]]) => {
        const middle = middleOf(on);
        const [startX, startY] = [middle.x + x, middle.y + y];
        const touch = new Touch({ identifier: Number(finger), target: middle.element, clientX: startX, clientY: startY });
        held.set(Number(finger), { touch, startX, startY });
        return touch;
      });
      tell('touchstart', changed);
    }),
    move: (places: Record<number, Place>) => step({ move: places }, () => {
      const changed = Object.entries(places).map(([finger, place]) => {
        const before = held.get(Number(finger));
        if (!before) throw new Error(`finger ${finger} is not down`);
        const to = typeof place === 'string' ? middleOf(place) : { x: before.startX + place[0], y: before.startY + place[1] };
        const touch = new Touch({ identifier: Number(finger), target: before.touch.target, clientX: to.x, clientY: to.y });
        held.set(Number(finger), { ...before, touch });
        return touch;
      });
      tell('touchmove', changed);
    }),
    up: (...lifted: number[]) => step({ up: lifted }, () => lift('touchend', lifted)),
    cancel: (...lifted: number[]) => step({ cancel: lifted }, () => lift('touchcancel', lifted)),
  };

  function lift(phase: Phase, lifted: number[]) {
    const changed = lifted.flatMap((finger) => held.get(finger)?.touch ?? []);
    for (const finger of lifted) held.delete(finger);
    tell(phase, changed);
  }
}
