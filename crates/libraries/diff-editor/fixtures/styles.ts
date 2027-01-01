// The styles of monaco-editor the viewer needs, read out of its own files. `src/page/dom/styles.rs` puts them in the page.
import './monaco-languages';
// @ts-expect-error a file as its text
import editor from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/widget/codeEditor/editor.css?raw';
// @ts-expect-error the same
import diffEditor from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/widget/diffEditor/style.css?raw';
// @ts-expect-error the same
import scrollbars from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/scrollbar/media/scrollbars.css?raw';
// @ts-expect-error the same
import sash from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/sash/sash.css?raw';
// @ts-expect-error the same
import viewLines from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/viewLines/viewLines.css?raw';
// @ts-expect-error the same
import currentLine from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/currentLineHighlight/currentLineHighlight.css?raw';
// @ts-expect-error the same
import decorations from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/decorations/decorations.css?raw';
// @ts-expect-error the same
import glyphMargin from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/glyphMargin/glyphMargin.css?raw';
// @ts-expect-error the same
import indentGuides from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/indentGuides/indentGuides.css?raw';
// @ts-expect-error the same
import lineNumbers from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/lineNumbers/lineNumbers.css?raw';
// @ts-expect-error the same
import linesDecorations from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/linesDecorations/linesDecorations.css?raw';
// @ts-expect-error the same
import margin from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/margin/margin.css?raw';
// @ts-expect-error the same
import marginDecorations from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/marginDecorations/marginDecorations.css?raw';
// @ts-expect-error the same
import scrollDecoration from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/scrollDecoration/scrollDecoration.css?raw';
// @ts-expect-error the same
import selections from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/selections/selections.css?raw';
// @ts-expect-error the same
import viewCursors from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/viewCursors/viewCursors.css?raw';
// @ts-expect-error the same
import wordWrapIndicator from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/wordWrapIndicator/wordWrapIndicator.css?raw';
// @ts-expect-error the same
import overlayWidgets from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/viewParts/overlayWidgets/overlayWidgets.css?raw';
// @ts-expect-error the same
import editContext from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/controller/editContext/native/nativeEditContext.css?raw';
// @ts-expect-error the same
import codicon from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/codicons/codicon/codicon.css?raw';
// @ts-expect-error the same
import pageFont from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/standalone-tokens.css?raw';
// @ts-expect-error the same
import mouseCursor from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/mouseCursor/mouseCursor.css?raw';
// @ts-expect-error the same
import colorSquares from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/colorPicker/browser/colorPicker.css?raw';
// @ts-expect-error the same
import wordMarks from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/wordHighlighter/browser/highlightDecorations.css?raw';
// @ts-expect-error the same
import bracketBoxes from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/bracketMatching/browser/bracketMatching.css?raw';
// @ts-expect-error the same
import hoverBox from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/hover/hoverWidget.css?raw';
// @ts-expect-error the same
import editorHover from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/hover/browser/hover.css?raw';
// @ts-expect-error the same
import links from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/links/browser/links.css?raw';
// @ts-expect-error the same
import unusualCharacters from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/unicodeHighlighter/browser/unicodeHighlighter.css?raw';
// @ts-expect-error the same
import stickyLines from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/stickyScroll/browser/stickyScroll.css?raw';
// @ts-expect-error the same
import inputBox from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/inputbox/inputBox.css?raw';
// @ts-expect-error the same
import findInput from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/findinput/findInput.css?raw';
// @ts-expect-error the same
import toggle from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/toggle/toggle.css?raw';
// @ts-expect-error the same
import contextView from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/contextview/contextview.css?raw';
// @ts-expect-error the same
import hints from '../../../../node_modules/monaco-editor/esm/vs/platform/hover/browser/hover.css?raw';
// @ts-expect-error the same
import findWidget from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/find/browser/findWidget.css?raw';
// @ts-expect-error the same
import findOptions from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/find/browser/findOptionsWidget.css?raw';
// @ts-expect-error the same
import message from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/message/browser/messageController.css?raw';
// @ts-expect-error the same
import aria from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/aria/aria.css?raw';
// @ts-expect-error the same
import banner from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/unicodeHighlighter/browser/bannerController.css?raw';
// @ts-expect-error the same
import actionBar from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/actionbar/actionbar.css?raw';
// @ts-expect-error the same
import quickInput from '../../../../node_modules/monaco-editor/esm/vs/platform/quickinput/browser/media/quickInput.css?raw';
// @ts-expect-error the same
import standaloneQuickInput from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/quickInput/standaloneQuickInput.css?raw';
// @ts-expect-error the same
import list from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/list/list.css?raw';
// @ts-expect-error the same
import tree from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/tree/media/tree.css?raw';
// @ts-expect-error the same
import iconLabel from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/iconLabel/iconlabel.css?raw';
// @ts-expect-error the same
import countBadge from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/countBadge/countBadge.css?raw';
// @ts-expect-error the same
import progressBar from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/progressbar/progressbar.css?raw';
// @ts-expect-error the same
import keyLabel from '../../../../node_modules/monaco-editor/esm/vs/base/browser/ui/keybindingLabel/keybindingLabel.css?raw';
import { rulesOfMenu } from './menu';
import { rulesOfBox } from './quick';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { StandaloneServices } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/standaloneServices.js';
// @ts-expect-error the same
import { IStandaloneThemeService } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/common/standaloneTheme.js';

/** Parts and looks this viewer does not have: high contrast, checks of the code, moved blocks, buttons in the middle,
 * and of the find widget and the hints what neither ever shows. */
const LEFT_OUT = /monaco-menu|overlaymessage \.message a|verbosity-|\.marker\b|status-bar|\.action|code-link|tokenized-source|monaco-hover (?:h\d|ul|ol|li|hr|\.code|button|\.monaco|\[role)|colorpicker-(?!color-decoration)|hc-black|hc-light|squiggly|[mM]oved|\.arrow-revert|editorCanvas|\.debug|orthogonal|horizontal\b.*sash|\.gutter\b(?!-)|(?<!workbench-hover\.)compact|diff-hidden-lines-disclosure|noModifications|symbolHighlight|smooth|cursor-phase|cursor-expand|underline|block-outline|(?<!monaco-sash|monaco-editor)\.mac\b|enable-user-select|scra\b|::-ms-clear|relative-current|\.mwh|lines-decorations|codicon-modifier|sticky-widget(?:\.peek| \.sticky-line-number \.codicon)|ime-text-area|edit-context-composition|custom-toggle\.monaco-checkbox|checkbox-|action-bar|\[popover\]|context-view\.fixed|button\.wide|\.locked\b|workbench-hover (?:a|hr|code)\b|managed-hover|hover-pointer\.(?:left|right)|reduce-motion|ibwrapper > input\b|monaco-editor\.(?:findM|currentF|findS)/;
/** What a theme's own rules have beyond that: guides between brackets, quick fixes, hovers, and the colors of text,
 * which `Theme::style_sheet` has. */
const LEFT_OUT_OF_THEME = /bracket-indent-guide|\.monaco-editor \.(vertical|horizontal-)|^:root|quickfix|\bhr\b|monaco-hover(?! \.hover-row)|workbench-hover|\.mtk|inlineSuggest|ghost-text|parameter-hints|suggest|rename|peekview|reference-zone|action-widget|codelens/i;
/** The colors that are drawn on a canvas or into an image. */
const DRAWN = [
  'editorWhitespace.foreground', 'editorOverviewRuler.border',
  'editorOverviewRuler.bracketMatchForeground', 'editorOverviewRuler.findMatchForeground',
  'editorOverviewRuler.selectionHighlightForeground', 'editorOverviewRuler.wordHighlightTextForeground',
  'editorUnicodeHighlight.border', 'editorOverviewRuler.rangeHighlightForeground',
];
/** Those that are drawn more or less transparent: `decorationsOverviewRuler.js` and `overviewRulerFeature.js`. */
const TRANSPARENT = [['editorCursor.foreground', 0.7], ['diffEditor.insertedTextBackground', 2], ['diffEditor.removedTextBackground', 2]] as const;
/** Those the find widget and the box over a text have in the styles of their elements. */
const OF_ELEMENTS = [
  'input-background', 'input-foreground', 'input-border', 'inputValidation-errorBackground', 'inputValidation-errorForeground', 'inputValidation-errorBorder',
  'inputOption-activeBorder', 'inputOption-activeForeground', 'inputOption-activeBackground',
  'quickInput-background', 'quickInput-foreground', 'quickInputTitle-background', 'widget-border', 'badge-background', 'badge-foreground', 'contrastBorder', 'progressBar-background',
  'menu-foreground', 'menu-background', 'menu-selectionBorder', 'list-hoverForeground', 'list-hoverBackground',
].map((name) => `--vscode-${name}`);
/** The signs in use. */
const SIGNS = ['diff-insert', 'diff-remove', 'fold', 'unfold', 'light-bulb', 'copy', 'chevron-right', 'chevron-down', 'arrow-up', 'arrow-down', 'close', 'selection', 'case-sensitive', 'whole-word', 'regex', 'widget-close', 'find-selection', 'find-previous-match', 'find-next-match', 'extensions-warning-message', 'index-zero'];

/** What the bar above a text and its cross never have. */
const LEFT_OUT_OF_BARS = /vertical|separator|disabled|select-container|dropdown|secondary|keybinding|custom-icon|monaco-button|\.icon(?![\w-])| p$/;

/** What the box over a text never has: a tree, boxes to check, groups, buttons of its rows, what is dragged, and motion. */
const LEFT_OUT_OF_BOX = /quick-input-tree|monaco-tree|checkbox|separator|hidden-input|modern-ui|quick-input-widget-|hover-host|drag|drop-|sticky|tl-(?:indent|twistie)|type-filter|pane-view|monaco-table|horizontal-scrolling|\.scrolling|entry-action|quick-input-(?:description|count|action|message|list-icon)|action-bar(?!.*custom-toggle)|hc-black|hc-light|context-menu|\.selected|\.long|\.active|discrete|infinite|@keyframes|iconpath|colored-icon|suffix|decoration-badge|icon-label::after|\.(?:bold|italic|nowrap|deprecated|strikethrough|disabled)\b/;

/** What a menu here never has: groups, menus in it, entries that cannot be chosen, and the looks of another program. */
const LEFT_OUT_OF_MENU = /modern-ui|hc-black|hc-light|monaco-submenu(?!\))|submenu-|(?<!not\(\.)separator|menu-header|select-container|secondary|disabled|reverse|\[popover\]|@supports|context-view-menu-motion-(?:open|close)/;

/** The rules at the top level of a file, each as its text on one line. */
function rulesOf(css: string): string[] {
  const text = css.replace(/\/\*[^]*?\*\//g, '');
  const rules: string[] = [];
  let [start, depth] = [0, 0];
  for (let at = 0; at < text.length; at++) {
    if (text[at] === '{') depth++;
    if (text[at] === '}' && --depth === 0) {
      rules.push(text.slice(start, at + 1).replace(/\s+/g, ' ').trim());
      start = at + 1;
    }
  }
  return rules;
}

/** A rule without the selectors of what is left out, or nothing. */
const kept = (rule: string): string[] => without(LEFT_OUT, rule);
function without(leftOut: RegExp, rule: string): string[] {
  const at = rule.indexOf('{');
  if (rule.startsWith('@')) return leftOut.test(rule) ? [] : [rule];
  const selectors = rule.slice(0, at).split(/,(?![^(]*\))/).map((selector) => selector.trim()).filter((selector) => !leftOut.test(selector));
  return selectors.length > 0 ? [`${selectors.join(', ')} ${rule.slice(at)}`] : [];
}

const FILES: string[] = [pageFont, mouseCursor, colorSquares, editor, editContext, diffEditor, scrollbars, sash, viewLines, currentLine, decorations, glyphMargin, indentGuides, lineNumbers, linesDecorations, margin, marginDecorations, scrollDecoration, selections, viewCursors, wordWrapIndicator, overlayWidgets, wordMarks, bracketBoxes, hoverBox, editorHover, links, unusualCharacters, stickyLines, inputBox, findInput, toggle, contextView, hints, findWidget, findOptions, message, aria];

const ofMenu = () => rulesOf(rulesOfMenu()).flatMap((rule) => without(LEFT_OUT_OF_MENU, rule));

function shared(): string[] {
  const own = [...FILES.flatMap(rulesOf).flatMap(kept), ...[actionBar, banner].flatMap(rulesOf).flatMap((rule) => without(LEFT_OUT_OF_BARS, rule)),
    // Of the field only what no other widget needs.
    ...[...rulesOf(inputBox), ...rulesOf(toggle)].filter((rule) => /ibwrapper > input\b|^\.monaco-inputbox \.monaco-action-bar/.test(rule)),
    ...[list, tree, iconLabel, countBadge, progressBar, keyLabel, quickInput, standaloneQuickInput].flatMap(rulesOf).flatMap((rule) => without(LEFT_OUT_OF_BOX, rule)),
    // It writes some of its own twice.
    ...new Set(rulesOf(rulesOfBox()).flatMap((rule) => without(LEFT_OUT_OF_BOX, rule)))];
  // The page brings the font itself.
  const signs = rulesOf(codicon).filter((rule) => rule.startsWith('.codicon'));
  const service = StandaloneServices.get(IStandaloneThemeService);
  const glyphs = rulesOf(service._codiconCSS).filter((rule) => SIGNS.some((sign) => rule.startsWith(`.codicon-${sign}:before`)));
  return [...own, ...signs, ...glyphs];
}

/** The rules a theme makes, with only the colors one of the rules reads. */
function themed(theme: string): string[] {
  monaco.editor.setTheme(theme);
  const service = StandaloneServices.get(IStandaloneThemeService);
  const rules = rulesOf(service._themeCSS).flatMap(kept).filter((rule) => !LEFT_OUT_OF_THEME.test(rule.slice(0, rule.indexOf('{'))));
  const reads = new Set([...OF_ELEMENTS, ...([...shared(), ...ofMenu(), ...rules].join('\n').match(/var\(--vscode-[\w-]+/g)?.map((name) => name.slice(4)) ?? [])]);
  return rules.map((rule) => rule.replace(/(--vscode-[\w-]+): [^;]+; ?/g, (whole, name: string) => (reads.has(name) ? whole : '')));
}

/** What a theme draws with. */
function drawn(theme: string): Record<string, string> {
  monaco.editor.setTheme(theme);
  const colors = StandaloneServices.get(IStandaloneThemeService).getColorTheme();
  return Object.fromEntries([
    ...DRAWN.map((name) => [name, colors.getColor(name).toString()]),
    ...TRANSPARENT.map(([name, factor]) => [name, colors.getColor(name).transparent(factor).toString()]),
  ]);
}

export default {
  'theme-colors': { call: drawn, inputs: [['vs'] as const, ['vs-dark'] as const] },
  'menu-styles': { call: ofMenu, inputs: [[]] },
  'styles': { call: shared, inputs: [[] as const] },
  'theme-styles': { call: themed, inputs: [['vs'] as const, ['vs-dark'] as const] },
};
