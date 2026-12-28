// Which command monaco-editor runs for each key, by where the keyboard is. The port reads these recordings, one for
// each system, as its tables of keys, and the labels of the keys the find widget names.
import './monaco-languages';
// @ts-expect-error monaco has no types for its own modules
import '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { KeybindingsRegistry } from '../../../../node_modules/monaco-editor/esm/vs/platform/keybinding/common/keybindingsRegistry.js';
// @ts-expect-error the same
import { EVENT_KEY_CODE_MAP } from '../../../../node_modules/monaco-editor/esm/vs/base/common/keyCodes.js';
// @ts-expect-error the same
import { StandaloneServices } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/standaloneServices.js';
// @ts-expect-error the same
import { IKeybindingService } from '../../../../node_modules/monaco-editor/esm/vs/platform/keybinding/common/keybinding.js';

interface Chord { ctrlKey: boolean; shiftKey: boolean; altKey: boolean; metaKey: boolean; keyCode: number }
interface Rule { keybinding: { chords: Chord[] }; command: string; when?: { evaluate(context: { getValue(key: string): unknown }): boolean } }
type Key = [number, boolean, boolean, boolean, boolean, string];

/** The browser does these itself in a page. Only a program with Node, as the recorder is, has keys for them. */
const OF_THE_BROWSER = ['editor.action.clipboardCopyAction', 'editor.action.clipboardCutAction', 'editor.action.clipboardPasteAction'];
const CONTEXT: Record<string, unknown> = {
  editorFocus: true, editorTextFocus: true, textInputFocus: true, editorReadonly: true, isInDiffEditor: true,
  inDiffEditor: true, editorHasSelection: true, editorLangId: 'typescript', editorTabMovesFocus: false,
};
const WITH_FIND = { ...CONTEXT, findWidgetVisible: true };
const IN_WIDGET = { ...WITH_FIND, editorTextFocus: false, textInputFocus: false, findWidgetFocused: true };
const IN_BOX = { ...CONTEXT, editorTextFocus: false, textInputFocus: false, inQuickInput: true, quickInputType: 'quickPick' };
/** In a text, in one with the find widget open, on a button of the widget, and in its field. */
const PLACES = {
  text: CONTEXT, textWithFind: WITH_FIND, widget: IN_WIDGET,
  field: { ...IN_WIDGET, findInputFocussed: true, historyNavigationWidgetFocus: true, historyNavigationForwardsEnabled: true, historyNavigationBackwardsEnabled: true },
  // In the box over a text, with the cursor of its field at the end or before that, and on its list.
  boxAtEnd: { ...IN_BOX, inputFocus: true, cursorAtEndOfQuickInputBox: true }, box: { ...IN_BOX, inputFocus: true }, list: { ...IN_BOX, listFocus: true },
};

/** Each key: the code a page gives it, whether ctrl, shift, alt and meta are down, and its command. */
function commandsOfKeys(place: keyof typeof PLACES) {
  const context: Record<string, unknown> = PLACES[place];
  const found = new Map<string, Key>();
  for (const rule of KeybindingsRegistry.getDefaultKeybindings() as Rule[]) {
    if (OF_THE_BROWSER.includes(rule.command) || (rule.when && !rule.when.evaluate({ getValue: (key) => context[key] }))) continue;
    const [{ ctrlKey, shiftKey, altKey, metaKey, keyCode }, second] = rule.keybinding.chords;
    const code = (EVENT_KEY_CODE_MAP as (number | undefined)[]).indexOf(keyCode);
    if (code < 0) continue;
    // Of two rules for a key the last one counts.
    found.set([code, ctrlKey, shiftKey, altKey, metaKey].join(), [code, ctrlKey, shiftKey, altKey, metaKey, second ? 'first of two keys' : rule.command]);
  }
  return [...found.values()].sort((one, other) => one[5].localeCompare(other[5]) || one[0] - other[0]);
}

/** What Escape does while several things wait for it. Nothing when it is for the page. */
function commandOfEscape(shift: boolean, waiting: string[]): string | null {
  const context: Record<string, unknown> = { ...CONTEXT, editorHasSelection: false, ...Object.fromEntries(waiting.map((name) => [name, true])) };
  const rules = (KeybindingsRegistry.getDefaultKeybindings() as Rule[]).filter(({ keybinding: { chords: [chord] }, when }) =>
    chord.keyCode === EVENT_KEY_CODE_MAP[27] && chord.shiftKey === shift && !chord.ctrlKey && !chord.altKey && !chord.metaKey && (!when || when.evaluate({ getValue: (key) => context[key] })));
  return rules.at(-1)?.command ?? null;
}
const WAITING = ['messageVisible', 'findWidgetVisible', 'editorHasMultipleSelections', 'editorHasSelection'];
const escapes = [false, true].flatMap((shift) => Array.from({ length: 16 }, (_, bits) => [shift, WAITING.filter((_name, index) => bits & (1 << index))] as const));

/** What a hint says after the name of a command. */
const labelOf = (command: string): string => StandaloneServices.get(IKeybindingService).appendKeybinding('', command);
const LABELED = [
  'toggleFindCaseSensitive', 'toggleFindWholeWord', 'toggleFindRegex', 'editor.action.previousMatchFindAction', 'editor.action.nextMatchFindAction',
  'toggleFindInSelection', 'closeFindWidget', 'togglePreserveCase', 'editor.action.replaceOne', 'editor.action.replaceAll',
];

const places = (Object.keys(PLACES) as (keyof typeof PLACES)[]).map((place) => [place] as const);
const recorded = (platform: 'win32' | 'darwin' | 'linux') => ({ call: commandsOfKeys, inputs: places, platform });
const labeled = (platform: 'win32' | 'darwin' | 'linux') => ({ call: labelOf, inputs: LABELED.map((command) => [command] as const), platform });
export default {
  'keys-windows': recorded('win32'), 'keys-mac': recorded('darwin'), 'keys-linux': recorded('linux'),
  'escapes': { call: commandOfEscape, inputs: escapes },
  'key-labels-windows': labeled('win32'), 'key-labels-mac': labeled('darwin'), 'key-labels-linux': labeled('linux'),
};
