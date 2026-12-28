import {
  CLICK_TOKEN,
  KEYBINDINGS,
  KEY_GROUP_ORDER,
  comboToAccelerator,
  detectConflicts,
  effectiveCombo,
  getKeybinding,
  isMouseCombo,
  mouseComboToButton,
  mouseComboTokens,
  normalizeCombo,
  scopesOverlap,
} from '../../../../../src/shared/keybindings/keybindings';
import type { KeyScope } from '../../../../../src/shared/keybindings/keybindings';
import { keyStateMatchesCombo } from '../../../../../src/shared/keybindings/keyboard-combo-match';
import { constant, each } from './shared';

const SCOPES: KeyScope[] = [
  'global', 'board', 'task-dialog', 'command-bar', 'panel', 'browser-pane', 'terminal', 'terminal-focused', 'dialog', 'conversation',
];

export const keybindings = {
  keybindings: constant([
    KEY_GROUP_ORDER,
    KEYBINDINGS.map((definition) => [
      definition.id,
      definition.label.id,
      definition.description?.id ?? null,
      definition.group,
      definition.scope,
      [definition.defaultCombo, definition.defaultComboAlt ?? null],
      [definition.rebindable, definition.terminalUnsafe === true, definition.hidden === true, definition.devOnly === true],
    ]),
  ]),
  'click-token': constant(CLICK_TOKEN),
  combo: {
    call: (combo: string) => ({
      normalized: normalizeCombo(combo),
      accelerator: comboToAccelerator(combo),
      isMouse: isMouseCombo(combo),
      tokens: mouseComboTokens(combo),
      button: mouseComboToButton(combo),
    }),
    inputs: each([
      ...new Set(KEYBINDINGS.flatMap(({ defaultCombo, defaultComboAlt }) => [defaultCombo, defaultComboAlt ?? ''])),
      'shift+mod+p', 'SHIFT+alt+CTRL+mod+z', 'Shift+Shift+a', 'Meta+K', 'p+Mod', 'Mod+', 'Mod++', '+', 'a', '\u00e9', 'Mod+\u00e9', '\u017f', '\u212a', '\u{1f600}',
      'F0', 'F1', 'F9', 'F01', 'F10', 'F24', 'F25', 'F124', 'f5', 'F', 'F5x', '0', 'Mod+9', 'Mod+12', 'Tab', 'tab', 'Escape', 'Space',
      'Mouse:Left', 'Mouse:Forward', 'Mouse:Forward+Mouse:Middle', 'Mouse:Left+Mouse:Back+Mouse:Middle+Mouse:Back', 'Mouse:Other+Mouse:Left+Mouse:Back',
      'Mouse:Middle+Mod', 'Mod+Mouse:Back', 'mouse:Middle', 'Mouse:',
    ]),
  },
  'effective-combo': {
    call: (id: string, overrides: Record<string, string> | null) => [effectiveCombo(id, overrides), getKeybinding(id)?.id ?? null],
    inputs: [
      ['settings.toggle', null], ['settings.toggle', {}], ['settings.toggle', { 'settings.toggle': 'Mod+J' }], ['settings.toggle', { 'settings.toggle': '' }],
      ['terminal.copy', { 'terminal.copy': 'Mod+J' }], ['session.cyclePrev', null], ['gone', { gone: 'Mod+J' }], ['', null],
    ],
  },
  'scopes-overlap': constant(SCOPES.flatMap((first) => SCOPES.map((second) => [first, second])).filter(([first, second]) => scopesOverlap(first, second))),
  'detect-conflicts': {
    call: (overrides: Record<string, string> | null, includeDevOnly: boolean, modIsCtrl: boolean) => detectConflicts(overrides, { includeDevOnly, modIsCtrl }),
    inputs: [
      null,
      { 'view.toggleSidebar': 'Mod+Shift+P' },
      { 'view.toggleSidebar': 'shift+mod+p', 'monitor.toggle': 'Mod+Shift+P', 'stats.toggle': 'Mod+C', 'panel.close': 'Mod+C' },
      { 'terminal.find': 'Mod+Shift+G' },
      { 'taskDetail.save': 'Mod+Shift+M' },
      { 'settings.toggle': 'Mod+Tab', 'app.restart': 'Mod+N', 'task.create': 'Ctrl+N' },
      { 'settings.toggle': 'Ctrl+V' },
      { 'settings.toggle': 'Ctrl+Mod+Enter', 'stats.toggle': 'Ctrl+Shift+V' },
      { 'panel.closeViaHeaderClick': 'Mouse:Back+Mouse:Middle', 'dictation.pushToTalk': 'Mouse:Middle+Mouse:Back', 'panel.close': 'Mouse:Middle+Mouse:Back' },
      { 'debug.toggleOverlay': 'Mod+Shift+S', 'view.toggleSidebar': 'Ctrl+Backquote' },
      { 'terminal.copy': 'Mod+Shift+S', gone: 'Mod+Shift+S', 'view.toggleSidebar': '' },
      { 'terminal.find': 'Mod+Shift+T' },
    ].flatMap((overrides) => [[false, false], [true, true], [false, true]].map((options) => [overrides, ...options])),
  },
  'key-state-matches-combo': {
    // One key against every set of held modifiers, on a Mac and off, which the answer names.
    call: (key: string, code: string, combo: string) =>
      Array.from({ length: 32 }, (_, bits) => bits)
        .filter((bits) =>
          keyStateMatchesCombo(
            { key, code, ctrlKey: (bits & 1) !== 0, metaKey: (bits & 2) !== 0, altKey: (bits & 4) !== 0, shiftKey: (bits & 8) !== 0 },
            combo,
            (bits & 16) !== 0,
          ),
        )
        .map((bits) => ['ctrl', 'meta', 'alt', 'shift', 'mac'].filter((_, place) => (bits & (1 << place)) !== 0).join(' ')),
    inputs: [
      ['p', 'KeyP', 'Mod+Shift+P'], ['P', 'KeyP', 'Mod+Shift+P'], ['p', 'KeyP', 'P'], ['p', 'KeyP', 'Alt+P'], ['\u03c0', 'KeyP', 'Alt+P'], ['\u03c0', 'KeyP', 'P'],
      ['\u212a', 'KeyK', 'Mod+K'], ['q', 'KeyP', 'mod+alt+p'], ['c', 'KeyC', 'Ctrl+C'], ['c', 'KeyC', 'Ctrl+Mod+C'], ['`', 'Backquote', 'Ctrl+Backquote'],
      ['\u00a7', 'Backquote', 'Ctrl+Shift+Backquote'], ['Backquote', 'KeyA', 'Backquote'], ['=', 'Equal', 'Mod+='], ['+', 'Equal', 'Mod+='],
      ['+', 'NumpadAdd', 'Mod+Shift+='], ['-', 'Minus', 'Mod+-'], ['F5', 'F5', 'F5'], ['f5', 'F5', 'F5'], ['1', 'Digit1', '1'], ['ArrowLeft', 'ArrowLeft', 'Alt+Shift+ArrowLeft'],
      ['', '', ''], ['\u00e9', 'Digit2', '\u00c9'],
    ],
  },
};
