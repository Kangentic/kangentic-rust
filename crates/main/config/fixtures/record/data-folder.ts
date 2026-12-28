// Where the data folder is, and what is wrong with one that cannot be made.
import os from 'node:os';
import { classifyDataDirState } from '../../../../../src/main/config/data-dir-failure';
import * as paths from '../../../../../src/main/config/paths';

// Top-level functions the original does not export.
const { resolveConfigDir, resolvePlatformConfigDir } = paths as unknown as Record<string, () => { dir: string; origin: string }>;

const setVariable = (name: string, value: string | null) => {
  if (value === null) delete process.env[name];
  else process.env[name] = value;
};

const folderOn = (platform: 'win32' | 'darwin' | 'linux', home: string, data: string, settings: string) => {
  const appData = platform === 'win32' ? 'APPDATA' : 'XDG_CONFIG_HOME';
  return {
    platform,
    call: (args: string[], dataDir: string | null, settingsFolder: string | null, homeFolder: string) => {
      const before = { argv: process.argv, homedir: os.homedir };
      process.argv = args;
      os.homedir = () => homeFolder;
      setVariable('KANGENTIC_DATA_DIR', dataDir);
      setVariable(appData, settingsFolder);
      try {
        return [resolveConfigDir(), resolvePlatformConfigDir()];
      } finally {
        process.argv = before.argv;
        os.homedir = before.homedir;
        setVariable('KANGENTIC_DATA_DIR', null);
        setVariable(appData, null);
      }
    },
    inputs: [
      [['app'], null, settings, home],
      [['app'], null, null, home],
      [['app'], null, '', home],
      [['app', `--data-dir=${data}`], null, settings, home],
      [['app', '--data-dir', data], null, settings, home],
      [['app', '--data-dir', '--flag'], null, settings, home],
      [['app', '--data-dir', '--data-dir=second'], null, settings, home],
      [['app', '--data-dir'], null, settings, home],
      [['app', '--data-dir='], null, settings, home],
      [['app', '--data-dir=', '--data-dir=second'], null, settings, home],
      [['app', '--data-dir', '', '--data-dir=second'], null, settings, home],
      [['app', '--data-dir=first', '--data-dir=second'], null, settings, home],
      [['app', '--data-directory=other'], null, settings, home],
      [['app', `--data-dir=${data}`], 'from-environment', settings, home],
      [['app', `--data-dir=${data}`], '', settings, home],
      // A name with spaces, and nothing but spaces.
      [['app', `--data-dir=${data} of mine`], null, settings, home],
      [['app', '--data-dir', `${data} of mine`], null, settings, home],
      [['app'], `${data} of mine`, settings, home],
      [['app', '--data-dir=  '], null, settings, home],
      [['app', '--data-dir', '  '], null, settings, home],
      [['app', `--data-dir=${data}`], '  ', settings, home],
    ],
  };
};

const windows = (folder: string, existing: string[], links: string[] = []) => [folder, existing, links, 'win32'];
const linux = (folder: string, existing: string[], links: string[] = []) => [folder, existing, links, 'linux'];

export default {
  'data-folder-windows': folderOn('win32', 'C:\\Users\\dev', 'D:\\data', 'C:\\Users\\dev\\AppData\\Roaming'),
  'data-folder-macos': folderOn('darwin', '/Users/dev', '/data', '/Users/dev/other'),
  'data-folder-linux': folderOn('linux', '/home/dev', '/data', '/home/dev/settings'),

  'classify-data-dir-state': {
    call: (folder: string, existing: string[], links: string[], platform: NodeJS.Platform) =>
      classifyDataDirState(folder, { exists: (target) => existing.includes(target), isLink: (target) => links.includes(target) }, platform),
    inputs: [
      windows('Z:\\kangentic\\data', []),
      windows('Z:\\kangentic\\data', ['Z:\\']),
      windows('C:\\Users\\dev\\data', ['C:\\', 'C:\\Users', 'C:\\Users\\dev', 'C:\\Users\\dev\\data']),
      windows('C:\\Users\\dev\\data', ['C:\\', 'C:\\Users'], ['C:\\Users\\dev']),
      windows('C:\\Users\\dev\\data', ['C:\\', 'C:\\Users'], ['C:\\Users\\dev\\data']),
      windows('C:/Users/dev', ['C:\\', 'C:\\Users'], ['C:\\Users\\dev']),
      windows('C:\\Users\\.\\gone\\..\\dev\\\\', ['C:\\', 'C:\\Users'], ['C:\\Users\\dev']),
      windows('C:\\..\\dev', ['C:\\'], ['C:\\dev']),
      ...['<', '>', ':', '"', '|', '?', '*'].map((character) => windows(`C:\\data${character}x`, ['C:\\'])),
      windows('Z:\\bad|name', []),
      windows('\\\\server\\share\\data', []),
      windows('\\\\server\\share\\data', ['\\\\server\\share\\'], ['\\\\server\\share\\data']),
      windows('\\\\server\\share\\data\\more', ['\\\\server\\share\\', '\\\\server\\share\\data'], ['\\\\server\\share\\data\\more']),
      linux('/data/kangentic', []),
      linux('/data/kangentic', ['/'], ['/data']),
      linux('/data/kangentic', ['/', '/data']),
      linux('/data/../other/./kangentic/', ['/', '/other'], ['/other/kangentic']),
      linux('/data/what?', ['/', '/data'], ['/data/what?']),
      linux('/data/a\\b', ['/', '/data'], ['/data/a\\b']),
      linux('/', ['/']),
    ],
  },
};
