// The folder in which a folder picker opens.
import { resolvePickerStartFolder } from '../../../../../../src/main/ipc/helpers/picker-start-folder';

const starts = {
  inputs: [undefined, '', '~', '~/code', '~\\code', '~code', '/there', '/gone', '~/gone'].map((requested) => [requested, '/home/dev', ['/there', '/home/dev/code', '\\home\\dev\\code', '~code']] as const),
  call: (requested: string | undefined, home: string, there: readonly string[]) => resolvePickerStartFolder(requested, home, (path) => there.includes(path)),
};

export default {
  'picker-start-windows': { ...starts, platform: 'win32' },
  'picker-start-linux': { ...starts, platform: 'linux' },
};
