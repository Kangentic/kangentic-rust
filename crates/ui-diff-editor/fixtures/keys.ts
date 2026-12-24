// Which command monaco-editor runs for each key while the cursor is in one of the two texts. The port reads these
// recordings, one for each system, as its table of keys.
import './monaco-languages';
// @ts-expect-error monaco has no types for its own modules
import '../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { KeybindingsRegistry } from '../../../node_modules/monaco-editor/esm/vs/platform/keybinding/common/keybindingsRegistry.js';
// @ts-expect-error the same
import { EVENT_KEY_CODE_MAP } from '../../../node_modules/monaco-editor/esm/vs/base/common/keyCodes.js';

interface Chord { ctrlKey: boolean; shiftKey: boolean; altKey: boolean; metaKey: boolean; keyCode: number }
interface Rule { keybinding: { chords: Chord[] }; command: string; when?: { evaluate(context: { getValue(key: string): unknown }): boolean } }
type Key = [number, boolean, boolean, boolean, boolean, string];

/** The browser does these itself in a page. Only a program with Node, as the recorder is, has keys for them. */
const OF_THE_BROWSER = ['editor.action.clipboardCopyAction', 'editor.action.clipboardCutAction', 'editor.action.clipboardPasteAction'];
const CONTEXT: Record<string, unknown> = {
  editorFocus: true, editorTextFocus: true, textInputFocus: true, editorReadonly: true, isInDiffEditor: true,
  inDiffEditor: true, editorHasSelection: true, editorLangId: 'typescript', editorTabMovesFocus: false,
};

/** Each key: the code a page gives it, whether ctrl, shift, alt and meta are down, and its command. */
function commandsOfKeys() {
  const found = new Map<string, Key>();
  for (const rule of KeybindingsRegistry.getDefaultKeybindings() as Rule[]) {
    if (OF_THE_BROWSER.includes(rule.command) || (rule.when && !rule.when.evaluate({ getValue: (key) => CONTEXT[key] }))) continue;
    const [{ ctrlKey, shiftKey, altKey, metaKey, keyCode }, second] = rule.keybinding.chords;
    const code = (EVENT_KEY_CODE_MAP as (number | undefined)[]).indexOf(keyCode);
    if (code < 0) continue;
    // Of two rules for a key the last one counts.
    found.set([code, ctrlKey, shiftKey, altKey, metaKey].join(), [code, ctrlKey, shiftKey, altKey, metaKey, second ? 'first of two keys' : rule.command]);
  }
  return [...found.values()].sort((one, other) => one[5].localeCompare(other[5]) || one[0] - other[0]);
}

const recorded = (platform: 'win32' | 'darwin' | 'linux') => ({ call: commandsOfKeys, inputs: [[]] as [][], platform });
export default { 'keys-windows': recorded('win32'), 'keys-mac': recorded('darwin'), 'keys-linux': recorded('linux') };
