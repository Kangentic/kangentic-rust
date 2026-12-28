import type { Task } from '../../../../../../src/shared/types';
import * as mentions from '../../../../../../src/renderer/utils/description-mentions';
import * as links from '../../../../../../src/renderer/utils/external-issue-link';
import { isChunkLoadError } from '../../../../../../src/renderer/utils/chunk-load-error';
import { findBoardTask } from '../../../../../../src/renderer/utils/board-task-index';
import { each } from './helpers';
import { withMain } from './page';

const texts = ['', '@', 'see @src/ma', 'a\n@b c', '\t@x\r\n', 'mail me@home', '@@x', '🚀 @né🚀w', 'no-break\u00a0@x', '  '];
const everyCursor = texts.flatMap((text) => Array.from({ length: text.length + 2 }, (_, cursor): [string, number, number] => [text, cursor, cursor]));

const urls = [
  '', 'not a link', 'https://example.com/a.md', 'https://github.com/owner/repo/issues/1', 'file:', 'file://', 'file:///', 'file:a.md', 'file:/a/b.md', 'FILE:///D:/a.md', ' file:///D:/a.md',
  'file:///D:/Notes/Work/Website%20relaunch.md', 'file:///home/dev/Notes/a.md', 'file://server/share/a.md', 'file://SERVER/share/A.MD', 'file://localhost/share/a.md', 'file:///x/%zz.md', 'file:///x/%', 'file:///x/%e9.md',
  'file:///x/%C3%A9%F0%9F%9A%80.md', 'file:///x/%ED%A0%80.md', 'file:///x/%C0%AF.md', 'file:///x/é🚀.md', 'file:///D:/Notes/a.md?query#fragment.md', 'file:///D|/a.md', 'file:///D|', 'file:///D|x/a.md', 'file:///D%7C/a.md', 'file://server/D|/a.md', 'file://D:/a.md', 'file:///D:/a/../../b.md', 'file:///a%2Fb.md', 'file:///a%5Cb.md',
  'file:\\\\\\D:\\a.md', 'file:///D:/tools/run.exe', 'file:///D:/a.md/', 'file:///d%3A/a.md', 'file://bad host/a.md', 'file:///a\tb\n.md', 'file://xn--e1afmkfd/a.md', 'file://пример/a.md', 'file:///D:/%00a.md', 'file:///1:/a.md', 'file:///İ.MD',
  // Slashes that meet, which a browser keeps, and `..` after a drive.
  'file:////server/share/a.md', 'file://server//share/a.md', 'file:////D:/a.md', 'file:///D|/../a.md', 'file:////../a.md', 'file:////D|/a.md', 'file://///x//a.md', 'file://localhost//s/a.md', 'file:///x//a.md', 'file:////D:/../a.md',
  'file:\\\\\\\\server\\a.md', 'file:/x//a.md', 'file:x//a.md', 'file:////', 'file:///x/..//a.md', 'file:///D:/../../a.md', 'file:/\t//x//a.md', 'file:///x//?q//a.md', 'file:file://x//a.md', 'file:////a//.md ',
  // A drive that is not first in the path, dots in every form, and hosts a link may not have.
  'file:///x/D:/../a.md', 'file:///x/D|/../../a.md', 'file:///D:/E:/../a.md', 'file:///D|/a|b.md', 'file:///x/../D|/../a.md', 'file:D|/../a.md', 'file://D|/../a.md', 'file://D:', 'file://server', 'file://h/D:/a.md', 'file://h/x/D:/../a.md',
  'file:///x/%2e%2E/a.md', 'file:///x/.%2e/a.md', 'file:///x/%2e/a.md', 'file:///x/y/..', 'file:///x/y/.', 'file:///D:/..', 'file:///..', 'file:///x/.../a.md', 'file:///x/a.md ?q', 'file:///x/a.md\u0001', 'file:///x#a/../b.md', 'file://?a.md', 'file:?a.md',
  'file://h:80/a.md', 'file://u@h/a.md', 'file://[::1]/a.md', 'file://127.1/a.md', 'file://D|x/a.md', 'file://%44%3A/a.md', 'file://h%2Fx/a.md', 'file://a..b/a.md', 'file:// /a.md', 'file://LOCALHOST/a.md', 'file:///x/%FFempty/a.md',
];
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

  'local-file-path-of': { call: links.localFilePathOf, inputs: each(urls) },
  'is-local-note-link': { call: links.isLocalNoteLink, inputs: each(urls) },
  'open-external-issue-link': {
    call: async (url: string) => {
      const opened: string[][] = [];
      const note = (kind: string) => async (target: string) => void opened.push([kind, target]);
      await withMain({ shell: { openPath: note('path'), openExternal: note('external') } }, () => links.openExternalIssueLink(url));
      return opened;
    },
    inputs: each(urls),
  },

  'is-chunk-load-error': {
    call: (message: string) => isChunkLoadError(new Error(message)),
    inputs: each([
      '', 'Failed to fetch dynamically imported module: http://localhost:5173/x.tsx', 'error loading dynamically imported module', 'Importing a module script failed.', 'Failed to load module script', 'Loading chunk 42 failed',
      'Loading CSS chunk foo failed', 'Cannot read properties of undefined (reading map)', 'LOADİNG CHUNK', 'Failed to fetch',
    ]),
  },

  'find-board-task': {
    call: (ids: string[], id: string) => findBoardTask(tasks(ids), id)?.title,
    inputs: [[[], 'a'], [['a', 'b'], 'b'], [['a', 'b'], 'c'], [['a', 'b', 'a'], 'a']],
  },
};
