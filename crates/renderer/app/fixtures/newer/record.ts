// What the app's hooks do and answer where the desktop app changed after 0.74.0. Recorded from a clone of its repo at 62d359c82 or later, with
// `node scripts/port-record.mjs crates/renderer/app/fixtures/newer/record.ts --original <the clone>`.
// First, so that the page of the scenes takes the place of the one it makes.
import '../../../../../scripts/port-record-page';
import type { Step } from '../../../hooks/fixtures/record/page';
import { go, playHook, ready, result, wait } from '../record/hooks';
import { fixedFlyouts, placed, places, type Options, type Place } from '../record/popover';

const loaded: Step = ['lay', 'config', { loading: false }];
const restarts = (answer: string): Step[] => [['clickToast', 'toast-1'], ['answer', 'updater.installUpdate', answer], result, ['toasts'], ['page']];

const inputs: Array<[string, Record<string, unknown>, Step[]]> = [
  ['updateToasts', {}, [go, result, ['lay', 'updater', ready('1.0.0')], result, ['lay', 'config', { loading: false }], result, ['toasts'],
    ['answer', 'test.updateConfig', { persisted: true }], ['lay', 'config', { config: { lastSeenReleaseNotesVersion: '1.0.0' } }], ['lay', 'updater', ready('1.0.0', 'waiting')],
    ['lay', 'updater', ready('1.1.0')], ['toasts'], ['fail', 'test.updateConfig', 'disk full'], ['dismissToast', 'toast-1'], result,
    ['lay', 'updater', ready('1.2.0')], result, ['openToast', 'toast-2'], result, ['toasts'],
    ['lay', 'updater', ready('1.3.0')], ['toasts'], ['lay', 'updater', { pageOpen: false }], result,
  ]],
  ['updateToasts', {}, [['lay', 'config', { loading: false, appVersion: '2.0.0' }], ['lay', 'updater', { landing: true, pageOpen: true, ...ready('2.1.0') }], go,
    ['landing'], ['lay', 'updater', { pageOpen: false }], wait(16), ['landing'], ['fail', 'test.updateConfig', 'disk full'], ['toasts'],
  ]],
  ['updateToasts', {}, [['lay', 'config', { loading: false }], ['lay', 'updater', { landing: true, pageOpen: false, ...ready('3.1.0', 'downloading') }], go, wait(16), ['landing'], ['lay', 'updater', ready('')], ['toasts']]],
  ['updateToasts', {}, [['lay', 'config', { loading: false }], ['lay', 'updater', { landing: true, pageOpen: false, ...ready('3.1.0', 'waiting') }], go, wait(16), ['landing'], ['answer', 'test.updateConfig', { persisted: true }], ['toasts']]],
  // The button restarts from there. Each scene has a version of its own, because the original keeps the last it told of.
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('4.0.0')], go, ['buttons'], ...restarts('restarting')]],
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('5.0.0')], go, ...restarts('waiting')]],
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('6.0.0')], go, ...restarts('unavailable')]],
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('7.0.0')], go, ['clickToast', 'toast-1'], ['fail', 'updater.installUpdate', 'no handler'], result, ['toasts'], ['page'], ...restarts('restarting')]],
  // One that asks for a password stays, and a newer version can need none.
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('8.0.0', 'ready', true)], go, ['buttons'], ...restarts('restarting'), ['lay', 'updater', ready('8.1.0')], ['buttons'], ['toasts']]],
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('9.0.0', 'ready', true)], go, ...restarts('waiting')]],
  // A blocked one has nothing to press.
  ['updateToasts', {}, [loaded, ['lay', 'updater', ready('10.0.0')], go, ['toasts'], ['lay', 'updater', ready('10.0.0', 'blocked')], result, ['toasts'], ['page'], ['lay', 'updater', ready('10.0.0')], ['toasts']]],
];

export default {
  hooks: { call: playHook, inputs },
  'fixed-flyout-position': { call: placed, inputs: fixedFlyouts.flatMap((option) => places.map((place): [Options, Place] => [option, place])) },
};
