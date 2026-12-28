// The bar monaco-editor puts above a text with more characters to frame than it frames, and when that is there.
import './monaco-languages';
import { onPage, type PlainElement } from './markup';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { StandaloneServices } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/standaloneServices.js';
// @ts-expect-error the same
import { IInstantiationService } from '../../../../node_modules/monaco-editor/esm/vs/platform/instantiation/common/instantiation.js';
// @ts-expect-error the same
import { UnicodeTextModelHighlighter } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/services/unicodeTextModelHighlighter.js';
// @ts-expect-error the same
import { UnicodeHighlighter } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/unicodeHighlighter/browser/unicodeHighlighter.js';

const { Emitter } = monaco;
const OPTIONS = { nonBasicASCII: false, ambiguousCharacters: true, invisibleCharacters: true, includeComments: false, includeStrings: true, allowedCodePoints: [], allowedLocales: ['en-US', 'en'], allowedCharacters: {} };

/** A step is a text that was looked through, another text that comes, or a click on the cross. */
type Step = ['look', string, number] | ['replace'] | ['close'];

/** What stands above the text after each step, and how high that is. */
function bannerAfter(steps: Step[]) {
  return onPage({ width: 1000, height: 800 }, () => {
    const changed = new Emitter();
    let shown: { node: PlainElement; height: number } | null = null;
    const editor = {
      onDidChangeModel: changed.event, onDidChangeConfiguration: new Emitter().event, hasModel: () => false, getOption: () => OPTIONS,
      setBanner: (node: PlainElement | null, height: number) => { shown = node && { node, height }; },
    };
    const highlighter = new UnicodeHighlighter(editor, null, { onDidChangeTrust: new Emitter().event, isWorkspaceTrusted: () => true }, StandaloneServices.get(IInstantiationService));
    const seen = steps.map((step) => {
      if (step[0] === 'look') {
        const lines = step[1].repeat(step[2]).split('\n');
        highlighter._updateState(UnicodeTextModelHighlighter.computeUnicodeHighlights({ getLineCount: () => lines.length, getLineContent: (line: number) => lines[line - 1] }, OPTIONS));
      } else if (step[0] === 'replace') changed.fire({});
      else shown?.node.querySelector('.action-label')?.parentElement?.tell('click', { button: 0, preventDefault() {}, stopPropagation() {}, stopImmediatePropagation() {} });
      return shown && { markup: shown.node.html, height: shown.height };
    });
    return seen;
  });
}

export default {
  banner: {
    call: bannerAfter,
    inputs: [
      [[['look', 'a\u0430 ', 1000], ['look', 'a\u0430 ', 1001], ['close'], ['look', 'a\u0430 ', 1001], ['replace'], ['look', 'a\u0430 ', 1001], ['replace']]],
      [[['look', 'a\u200B ', 1001]]], [[['look', 'a\u200B\u0430 ', 501]]], [[['look', 'a\u200B\u0430\u200B ', 400]]],
    ] as [Step[]][],
  },
};
