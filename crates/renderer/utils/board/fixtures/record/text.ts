import type { Task } from '../../../../../../src/shared/types';
import * as mentions from '../../../../../../src/renderer/utils/description-mentions';
import { findBoardTask } from '../../../../../../src/renderer/utils/board-task-index';
import { each } from './helpers';

const texts = ['', '@', 'see @src/ma', 'a\n@b c', '\t@x\r\n', 'mail me@home', '@@x', '🚀 @né🚀w', 'no-break\u00a0@x', '  '];
const everyCursor = texts.flatMap((text) => Array.from({ length: text.length + 2 }, (_, cursor): [string, number, number] => [text, cursor, cursor]));

// Only the id, which is all the original reads, and a title that says which task it is.
const tasks = (ids: string[]) => ids.map((id, index) => ({ id, title: `task ${index}` })) as Task[];

export default {
  'detect-description-mention-trigger': { call: mentions.detectDescriptionMentionTrigger, inputs: [...everyCursor, ['@abc', 1, 3]] },
  'replace-description-range': {
    call: mentions.replaceDescriptionRange,
    inputs: [['see @ma', 4, 7, 'src/main.ts '], ['', 0, 0, 'a'], ['abc', 2, 1, 'X'], ['abc', 9, 12, 'X'], ['🚀 @né', 3, 6, '🚀🚀'], ['abc', 0, 3, ''], ['🚀', 1, 1, ''], ['🚀🚀', 1, 3, '']],
  },
  'extend-mention-range': {
    call: mentions.extendDescriptionMentionRangeForTrailingSpace,
    inputs: [['a b', 1, 'x '], ['a b', 1, 'x'], ['ab', 1, 'x '], ['ab', 2, 'x '], ['ab', 9, 'x '], ['🚀 b', 2, 'x '], ['a\u00a0b', 1, 'x ']],
  },
  'basename-of-mention-path': { call: mentions.basenameOfMentionPath, inputs: each(['', 'a', 'a/b/c.ts', 'a/', '/', 'a\\b', 'é/🚀']) },

  'find-board-task': {
    call: (ids: string[], id: string) => findBoardTask(tasks(ids), id)?.title,
    inputs: [[[], 'a'], [['a', 'b'], 'b'], [['a', 'b'], 'c'], [['a', 'b', 'a'], 'a']],
  },
};
