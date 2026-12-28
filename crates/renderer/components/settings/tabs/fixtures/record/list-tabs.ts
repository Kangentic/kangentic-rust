// The Shortcuts and Prompts tabs.
import type { BoardPromptFiles } from '../../../../../../../src/shared/board/board-prompts';
import { OPEN, type TabState } from './state';

export const EDITOR = { id: 'editor', label: 'Open editor', icon: 'code', command: 'code .', source: 'team' as const };
export const TERMINAL = { id: 'terminal', label: 'Open terminal', icon: 'terminal', command: 'wt', source: 'team' as const };
export const MINE = { id: 'mine', label: 'Mine', command: 'code "{{cwd}}"', source: 'local' as const };

const own = (id: string, name: string, more = {}) => ({ id, name, message: `Say ${name}.`, ...more });
export const PROMPTS: BoardPromptFiles = {
  team: [own('tidy', 'Tidy up', { icon: 'sparkles' }), { starter: 'review-board', name: 'Review the board', message: 'Look at it.' }],
  local: [own('plan', 'Plan my day', { icon: 'no-such-icon' }), { starter: 'review-backlog', removed: true }],
};
const read = (prompts: BoardPromptFiles): TabState => ({ ...OPEN, prompts, promptsRead: true });

export const listTabs: [string, TabState][] = [
  ['shortcuts', OPEN],
  ['shortcuts', { ...OPEN, shortcuts: [EDITOR, TERMINAL, MINE] }],
  ['shortcuts', { ...OPEN, shortcuts: [{ ...EDITOR, label: '', icon: 'no-such-icon' }] }],
  ['boardPrompts', {}],
  ['boardPrompts', OPEN],
  ['boardPrompts', read({ team: [], local: [] })],
  ['boardPrompts', read(PROMPTS)],
  // Both files were written by hand, with one id.
  ['boardPrompts', read({ team: [own('same', 'Ours')], local: [own('same', 'Mine')] })],
];
