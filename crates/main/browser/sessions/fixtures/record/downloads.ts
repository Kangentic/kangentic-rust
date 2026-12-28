// The name a downloaded file gets.
import { uniqueDownloadPath } from '../../../../../../src/main/browser/webview-download-policy';

const NAMES = [
  'report.pdf', 'LICENSE', 'archive.tar.gz', '.gitignore', 'a.', '..a', 'x..', '...', 'a b/ ', 'dir/', '../../x.tar.gz', 'a/b\\c.pdf',
  'C:evil.txt', 'C:\\evil.txt', '1:odd.txt', 'caf\u00e9 \u{1F600}.txt',
];
const TAKEN = ['report.pdf', 'report (1).pdf', 'LICENSE', 'archive.tar.gz', '.gitignore', 'a.', '..a', 'x..', '...', 'c.pdf', 'evil.txt'];

/** `separator` is the platform's own, so what follows the folder is the name. */
const nameIn = (separator: string) => (fileName: string, taken: string[]): string => {
  const folder = `${separator}downloads`;
  const inFolder = (name: string) => `${folder}${separator}${name}`;
  return uniqueDownloadPath(folder, fileName, (candidate) => taken.some((name) => candidate === inFolder(name))).slice(folder.length + 1);
};
const inputs = NAMES.flatMap((name) => [[name, []], [name, TAKEN]] as [string, string[]][]);

export default {
  'download-name-windows': { platform: 'win32', call: nameIn('\\'), inputs },
  'download-name-posix': { platform: 'linux', call: nameIn('/'), inputs },
};
