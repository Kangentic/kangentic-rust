// The gate that holds the terminals during a drag: what happens to it, and what it does.
import { mock } from 'node:test';
import { beginManagerResize, createManagerResizeGate, type ManagerResizeGesture } from '../../../../../src/renderer/window-manager/terminal/manager-resize-gate';
import { scheduleWindowTerminalResize } from '../../../../../src/renderer/window-manager/terminal/resize-coalescer';

type Step =
  | [does: 'begin', name: string, owner: string, pointerId: number, endsItself?: boolean]
  | [does: 'end', name: string]
  | [does: 'defer', name: string]
  | [does: 'send', type: string, pointer?: { pointerId?: number; buttons?: number; button?: number }]
  | [does: 'wait', milliseconds: number]
  // A release its owner answers: the gate hears it first, then the owner ends the drag.
  | [does: 'release', name: string, pointerId: number]
  | [does: 'dispose'];

const play = async (steps: Step[]) => {
  mock.timers.enable({ apis: ['Date', 'setTimeout'], now: 1000 });
  try {
    const log: unknown[] = [];
    const target = new EventTarget();
    const heard = new Set<string>();
    const { addEventListener, removeEventListener } = target;
    target.addEventListener = (type: string, ...rest) => { heard.add(type); addEventListener.call(target, type, ...rest); };
    target.removeEventListener = (type: string, ...rest) => { heard.delete(type); removeEventListener.call(target, type, ...rest); };
    const gate = createManagerResizeGate(
      target,
      (event, detail) => log.push([event, detail]),
      { onWindowResizeEnd: () => log.push('resize terminals') },
    );
    const gestures = new Map<string, ManagerResizeGesture>();
    const send = (type: string, pointer: object) => target.dispatchEvent(Object.assign(new Event(type), pointer));
    const left = [];
    for (const step of steps) {
      if (step[0] === 'begin') {
        const [, name, owner, pointerId, endsItself] = step;
        gestures.set(name, gate.begin(owner, pointerId, () => {
          log.push(`finish ${name}`);
          if (endsItself) gestures.get(name)!.end();
        }));
      } else if (step[0] === 'end') gestures.get(step[1])!.end();
      else if (step[0] === 'defer') gate.deferUntilEnds(() => log.push(`run ${step[1]}`));
      else if (step[0] === 'send') send(step[1], step[2] ?? {});
      else if (step[0] === 'wait') mock.timers.tick(step[1]);
      else if (step[0] === 'release') {
        send('pointerup', { pointerId: step[2], buttons: 0, button: 0 });
        gestures.get(step[1])!.end();
      } else gate.dispose();
      await Promise.resolve();
      await Promise.resolve();
      left.push({ log: log.splice(0), isInProgress: gate.isInProgress(), hears: [...heard].sort() });
    }
    return left;
  } finally {
    mock.timers.reset();
  }
};

/** How often the terminals were told to resize at each step. */
const coalesce = async (steps: ('schedule' | 'begin' | 'end' | 'wait')[]) => {
  let told = 0;
  const page = globalThis as { window?: unknown };
  const before = page.window;
  page.window = { dispatchEvent: (event: Event) => { if (event.type === 'terminal-panel-resize') told += 1; } };
  const open: ManagerResizeGesture[] = [];
  const left: number[] = [];
  try {
    for (const step of steps) {
      if (step === 'schedule') scheduleWindowTerminalResize();
      else if (step === 'begin') open.push(beginManagerResize('test', 1, () => {}));
      else if (step === 'end') open.shift()!.end();
      else await Promise.resolve();
      left.push(told);
      told = 0;
    }
  } finally {
    for (const gesture of open) gesture.end();
    await Promise.resolve();
    page.window = before;
  }
  return left;
};

const up = { pointerId: 1, buttons: 0, button: -1 };
const held = { pointerId: 1, buttons: 1, button: -1 };
const resize: Step = ['send', 'resize'];
const frame: Step = ['wait', 16];

export const gateRecordings = {
  'resize-coalescer': {
    call: coalesce,
    inputs: [
      [['schedule', 'schedule', 'wait', 'wait', 'schedule', 'wait']],
      [['begin', 'schedule', 'schedule', 'wait', 'end', 'wait', 'wait']],
      [['begin', 'begin', 'schedule', 'end', 'wait', 'end', 'schedule', 'wait']],
      [['schedule', 'begin', 'schedule', 'wait', 'end', 'wait']],
    ],
  },
  'manager-resize-gate': {
    call: play,
    inputs: ([
      [['begin', 'a', 'test', 1], ['end', 'a'], ['end', 'a']],
      [['begin', 'a', 'first', 1], ['begin', 'b', 'second', 2], ['end', 'a'], ['end', 'a'], ['end', 'b']],
      [['begin', 'a', 'first', 1], ['begin', 'b', 'second', 2], ['defer', 'one'], ['defer', 'two'], ['end', 'a'], ['end', 'b'], ['begin', 'c', 'third', 1], ['end', 'c']],
      [['defer', 'early'], ['begin', 'a', 'first', 1], ['end', 'a']],
      // The button is up, and nobody ended the drag.
      [['begin', 'a', 'window-resize', 1, true], ['defer', 'refit'], ['send', 'pointermove', held], ['send', 'pointermove', up], ['send', 'pointermove', up]],
      [['begin', 'a', 'window-resize', 1], ['send', 'pointerover', held], ['send', 'pointerover', up]],
      [['begin', 'a', 'window-resize', 1], ['send', 'pointermove', { ...up, pointerId: 2 }], ['send', 'pointerup', { ...up, pointerId: 2 }], ['wait', 0]],
      [['begin', 'a', 'window-resize', 1], ['send', 'pointerdown', { ...held, button: 2, buttons: 3 }], ['send', 'pointerdown', { ...held, button: 0 }]],
      [['begin', 'a', 'window-resize', 1], ['send', 'pointerdown', { ...held, button: 2, buttons: 2 }]],
      // A release.
      [['begin', 'a', 'tile-splitter', 1], ['release', 'a', 1], ['wait', 5]],
      [['begin', 'a', 'tile-splitter', 1], ['send', 'pointerup', up], ['wait', 5]],
      [['begin', 'a', 'tile-splitter', 1], ['send', 'pointercancel', up], ['wait', 5]],
      [['begin', 'a', 'panel', 1], ['release', 'a', 1], ['begin', 'b', 'panel', 1], ['wait', 5], ['end', 'b']],
      [['begin', 'a', 'first', 1], ['begin', 'b', 'second', 7], ['defer', 'refit'], ['send', 'blur']],
      // The edge of the app's window.
      [resize, ['wait', 300], resize],
      [resize, frame, resize, ['defer', 'one'], frame, resize, ['defer', 'two'], ['wait', 149], ['wait', 1], frame, resize],
      [resize, ['wait', 149], resize, ['wait', 149], resize, ['wait', 150]],
      [resize, ['wait', 150], resize],
      [resize, frame, resize, ['send', 'pointermove', up], ['send', 'blur'], ['wait', 400]],
      [['begin', 'a', 'tile-splitter', 1], resize, frame, resize, ['wait', 150], ['end', 'a']],
      [['begin', 'a', 'tile-splitter', 1], resize, frame, resize, ['defer', 'refit'], ['wait', 150], ['end', 'a']],
      [['dispose'], resize, frame, resize],
      [['begin', 'a', 'tile-splitter', 1], resize, frame, resize, ['dispose'], ['wait', 400]],
    ] as Step[][]).map((steps) => [steps]),
  },
};
