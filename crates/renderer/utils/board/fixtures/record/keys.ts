/** Shortcuts, and the pointer events that end a push-to-talk hold. */
import { holdEndFromPointer } from '../../../../../../src/renderer/utils/dictation-hold';
import * as keybindings from '../../../../../../src/renderer/utils/keybindings';
import { constant, each, pairs, seeded } from './helpers';

const keyCombos = [
  '', 'F5', 'Escape', 'Mod+N', 'Mod+n', 'Mod+Shift+P', 'Mod+Alt+Shift+D', 'Ctrl+C', 'Ctrl+Tab', 'Ctrl+Shift+Tab', 'Ctrl+Backquote', 'Mod+=', 'Mod+Shift+=', 'Mod+ArrowLeft',
  'Alt+ArrowUp', 'mod+shift+ArrowDown', 'ArrowRight', 'SHIFT+a', 'Hyper+x', 'Mod+1', 'Mod+\u00e9', 'Mod+\u00df', 'Mod+\u{1f600}', 'Mod++', '+', 'Mod+Mouse:Left', 'Shift+Mouse:Left',
];
const mouseCombos = ['Mouse:Left', 'Mouse:Middle', 'Mouse:Back', 'Mouse:Forward', 'Mouse:Back+Mouse:Forward', 'Mouse:Middle+Mouse:Back', 'Mouse:Back+Mouse:Back', 'Mouse:Other'];
const combos = [...keyCombos, ...mouseCombos];

const next = seeded(77);
const pick = <Value>(values: readonly Value[]) => values[next(values.length)];
const keys = [
  ['p', 'KeyP'], ['P', 'KeyP'], ['n', 'KeyN'], ['N', 'KeyN'], ['d', 'KeyD'], ['\u00ce', 'KeyD'], ['\u00ce', 'KeyE'], ['c', 'KeyC'], ['C', 'KeyC'], ['=', 'Equal'], ['+', 'Equal'], ['Tab', 'Tab'], ['`', 'Backquote'], ['~', 'Backquote'],
  ['Dead', 'Backquote'], ['\u00b2', 'Backquote'], ['`', 'IntlBackslash'], ['F5', 'F5'], ['Escape', 'Escape'], ['Enter', 'Enter'], ['ArrowLeft', 'ArrowLeft'], ['ArrowUp', 'ArrowUp'], ['ArrowDown', 'ArrowDown'], ['1', 'Digit1'], [' ', 'Space'],
  ['\u00e9', 'KeyE'], ['\u017f', 'KeyS'], ['Control', 'ControlLeft'], ['Shift', 'ShiftLeft'], ['Alt', 'AltLeft'], ['Meta', 'MetaLeft'], ['a', 'KeyA'], ['A', 'KeyA'], ['x', 'KeyX'],
];
const flags = [false, true];
const presses = keys.flatMap(([key, code]) => flags.flatMap((ctrlKey) => flags.flatMap((metaKey) => flags.flatMap((altKey) => flags.map((shiftKey) => ({ key, code, ctrlKey, metaKey, altKey, shiftKey }))))));
/** A press that is the combo on one of the systems, with now and then one more modifier. */
const likely = Array.from({ length: 400 }, () => {
  const combo = pick(keyCombos);
  const words = combo.toLowerCase().split('+');
  const mainKey = combo.split('+').at(-1) ?? '';
  const isMac = next(2) === 0;
  const mainKeys = keys.filter(([key, code]) => key.toLowerCase() === mainKey.toLowerCase() || code === mainKey || (mainKey === '=' && key === '+'));
  const [key, code] = mainKeys.length > 0 ? pick(mainKeys) : pick(keys);
  const down = (name: string) => words.includes(name) !== (next(12) === 0);
  return [{ key, code, ctrlKey: down('ctrl') || (!isMac && words.includes('mod')), metaKey: isMac && words.includes('mod'), altKey: down('alt'), shiftKey: down('shift') }, combo];
});

const pointers = ['pointerdown', 'pointermove', 'pointerup', 'pointercancel'].flatMap((type) =>
  [-1, 0, 1, 2, 3, 4].flatMap((button) => [0, 1, 4, 8, 16, 9, 12, 24, 28, 31].map((buttons) => ({ type, button, buttons, pointerType: 'mouse' }))));
const others = [...pointers.filter((_, index) => index % 7 === 0).map((event) => ({ ...event, pointerType: 'touch' })), { type: 'pointercancel', button: 0, buttons: 0, pointerType: 'pen' }];
const onMouseCombos = [...pairs([...pointers, ...others], mouseCombos.slice(1, 6)), ...pairs(others, ['Mod+N', 'Mouse:Left'])];

const recordings = (platform: 'win32' | 'darwin') => ({
  [`is-mac-${platform}`]: { ...constant(keybindings.IS_MAC), platform },
  [`matches-combo-${platform}`]: { call: keybindings.matchesCombo, inputs: [...pairs(presses.filter((_, index) => index % 23 === 0), combos), ...likely] as never, platform },
  [`format-combo-segments-${platform}`]: { call: (combo: string) => [keybindings.formatComboSegments(combo), keybindings.formatCombo(combo)], inputs: each(combos), platform },
  [`combo-from-event-${platform}`]: { call: keybindings.comboFromEvent, inputs: each(presses) as never, platform },
});

const all = {
  'modifier-key-names': constant([...keybindings.MODIFIER_KEY_NAMES]),
  ...recordings('win32'),
  ...recordings('darwin'),
  'pointer-combos': {
    call: (event: PointerEvent, combo: string) => ({
      press: keybindings.matchesCombo(event, combo),
      release: keybindings.matchesMouseRelease(event, combo),
      chord: keybindings.matchesMouseChordPress(event, combo),
      ofCombo: keybindings.isMouseComboButton(event.button, combo),
      holdEnd: holdEndFromPointer(event, combo),
    }),
    inputs: onMouseCombos as never,
  },
  'combo-from-pointer': { call: (event: PointerEvent) => [keybindings.comboFromPointerEvent(event), keybindings.heldMouseTokens(event.buttons)], inputs: each(pointers) as never },
};

// The hooks record it too, for how a hold ends. The rest of each answer is tested here.
export const pointerCombosEntry = { 'pointer-combos': all['pointer-combos'] };
export default all;
