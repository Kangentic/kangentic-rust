/** What is copied from the two sides of a diff. */
import * as diff from '../../../../../../../../src/renderer/utils/diff-clipboard';
import { pairs } from '../../../../../../utils/board/fixtures/record/helpers';

type Side = { focus: boolean; text: string | null };
const editor = ({ focus, text: selected }: Side) => ({
  hasTextFocus: () => focus,
  getSelection: () => (selected === null ? null : { isEmpty: () => selected === '' }),
  getModel: () => ({ getValueInRange: () => selected }),
}) as never;
const sides: Side[] = [{ focus: false, text: null }, { focus: false, text: '' }, { focus: false, text: 'x' }, { focus: true, text: '' }, { focus: true, text: 'y' }];

export default {
  'diff-selection': {
    call: async (modified: Side, original: Side, preferred: Side | null) => {
      const copied: string[] = [];
      const source = { getModifiedEditor: () => editor(modified), getOriginalEditor: () => editor(original) };
      const { electronAPI } = window;
      Object.assign(window, { electronAPI: { clipboard: { writeText: async (value: string) => void copied.push(value) } } });
      try {
        await diff.copyDiffSelection(source, preferred ? editor(preferred) : undefined);
      } finally {
        Object.assign(window, { electronAPI });
      }
      return [diff.getDiffSelectionText(source, preferred ? editor(preferred) : undefined), copied];
    },
    inputs: pairs(sides, sides).flatMap(([modified, original]) => [null, ...sides].map((preferred): [Side, Side, Side | null] => [modified, original, preferred])),
  },
};
