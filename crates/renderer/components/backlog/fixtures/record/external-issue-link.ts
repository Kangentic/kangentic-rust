/** What opens for the link of an issue: a note of this computer, or a page. */
import * as links from '../../../../../../src/renderer/utils/external-issue-link';
import { each } from '../../../../utils/board/fixtures/record/helpers';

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

export const externalIssueLinks = {
  'local-file-path-of': { call: links.localFilePathOf, inputs: each(urls) },
  'is-local-note-link': { call: links.isLocalNoteLink, inputs: each(urls) },
  'open-external-issue-link': {
    call: async (url: string) => {
      const opened: string[][] = [];
      const note = (kind: string) => async (target: string) => void opened.push([kind, target]);
      const { electronAPI } = window;
      Object.assign(window, { electronAPI: { shell: { openPath: note('path'), openExternal: note('external') } } });
      try {
        await links.openExternalIssueLink(url);
      } finally {
        Object.assign(window, { electronAPI });
      }
      return opened;
    },
    inputs: each(urls),
  },
};
