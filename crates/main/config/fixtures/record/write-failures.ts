// What the user and the developers are told of a write that failed.
import util from 'node:util';
import * as notice from '../../../../../src/main/config/write-failure-notice';

// Top-level functions the original does not export.
const { buildUserMessage, toPathFreeError } = notice as unknown as {
  buildUserMessage: (error: unknown) => string;
  toPathFreeError: (error: unknown, errno: string, syscall: string) => Error;
};

const codes = ['ENOSPC', 'EACCES', 'EPERM', 'EBUSY', 'EROFS', 'EBADF', 'ENODEV', 'ENXIO', 'EIO', 'ENOENT', 'EEXIST', 'UNKNOWN'];
const calls = ['open', 'rename', 'write', 'mkdir'];

const failuresOn = (platform: 'win32' | 'linux') => ({
  platform,
  call: (code: string, syscall: string) => {
    const error = Object.assign(new Error(`${code}: words, ${syscall} '/secret/a'`), { code, syscall });
    return [buildUserMessage(error), notice.isRenameOntoHeldFile(error), toPathFreeError(error, code, syscall).message];
  },
  inputs: codes.flatMap((code) => calls.map((call) => [code, call])),
});

const systemErrors = new Map([...util.getSystemErrorMap().values()].map(([code, text]) => [code, text]));

export default {
  'write-failure-windows': failuresOn('win32'),
  'write-failure-linux': failuresOn('linux'),

  // Node's own words, which the app shows as they are.
  'errno-text': {
    call: (code: string) => systemErrors.get(code),
    inputs: [
      'EACCES', 'EAGAIN', 'EBADF', 'EBUSY', 'EEXIST', 'EINVAL', 'EIO', 'EISDIR', 'ELOOP', 'EMFILE', 'ENAMETOOLONG', 'ENFILE', 'ENODEV', 'ENOENT', 'ENOMEM', 'ENOSPC',
      'ENOTDIR', 'ENOTEMPTY', 'ENOTSUP', 'ENXIO', 'EPERM', 'EROFS', 'ETIMEDOUT', 'ETXTBSY', 'EXDEV', 'UNKNOWN',
    ].map((code) => [code]),
  },
};
