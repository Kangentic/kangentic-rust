// What the field of the find widget shows as the reader goes through earlier searches, which all viewers share.
import './monaco-languages';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { HistoryInputBox } from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/inputbox/inputBox.js';
// @ts-expect-error the same
import { HistoryNavigator } from '../../../../node_modules/monaco-editor/esm/vs/base/common/history.js';
// @ts-expect-error the same
import { FindWidgetSearchHistory } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/find/browser/findWidgetSearchHistory.js';

/** Which of the two fields, what is done there, and what is typed. */
type Step = [0 | 1, 'type', string] | [0 | 1, 'note' | 'previous' | 'next'];

/** Does the steps in two fields, and reads the text of the field after each. */
function goThrough(steps: Step[]) {
  const stored = new Map<string, string>();
  const history = new FindWidgetSearchHistory({ get: (key: string) => stored.get(key), store: (key: string, value: string) => void stored.set(key, value) });
  const fields = [0, 1].map(() => {
    // Without its elements. The text it shows is all that is asked of them.
    const field = Object.create(HistoryInputBox.prototype);
    Object.defineProperty(field, 'value', { value: '', writable: true });
    field.history = new HistoryNavigator(history, 100);
    return field;
  });
  return steps.map((step) => {
    const field = fields[step[0]];
    if (step[1] === 'type') field.value = step[2];
    else if (step[1] === 'note') field.addToHistory();
    else if (step[1] === 'previous') field.showPreviousValue();
    else field.showNextValue();
    return field.value as string;
  });
}

const WORDS = ['one', 'two', 'three', 'four', ''];
const random = Array.from({ length: 80 }, (_, index) => {
  const next = counter(index + 900);
  const steps = Array.from({ length: 30 }, (): Step => {
    const field = next(3) === 0 ? 1 : 0;
    const which = next(12);
    if (which < 3) return [field, 'type', WORDS[next(WORDS.length)]];
    return [field, which < 6 ? 'note' : which < 10 ? 'previous' : 'next'];
  });
  return [steps] as const;
});
/** More than are kept, and then back past the oldest. */
const many: Step[] = [
  ...Array.from({ length: 104 }, (_, index) => index).flatMap((index): Step[] => [[0, 'type', `word ${index}`], [0, 'note']]),
  ...Array.from({ length: 102 }, (): Step => [0, 'previous']), [0, 'next'], [0, 'next'],
];

export default { 'find-history': { call: goThrough, inputs: [...random, [many] as const] } };
