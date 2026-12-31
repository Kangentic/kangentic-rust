/**
 * Has Windows forget the files that it keeps in memory, so that the next start reads its own from the disk, as the first one after the
 * computer started does. A computer of GitHub cannot be started again in the middle of a job.
 *
 * It slows down everything on the computer for a while, so it runs on a computer of GitHub only.
 */
import { createRequire } from 'node:module';
import process from 'node:process';
import { onWindowsOfGitHubOnly } from './installed.mjs';

const SYSTEM_MEMORY_LIST_INFORMATION = 80;
/** What was changed goes to the disk first, because Windows forgets only what lies there too. */
const [WRITE_CHANGED, FORGET_UNUSED] = [3, 4];
const TOKEN_ADJUST_PRIVILEGES = 0x0020;
const TOKEN_QUERY = 0x0008;
const SE_PRIVILEGE_ENABLED = 2;
const PRIVILEGE = 'SeProfileSingleProcessPrivilege';

export function forgetFiles() {
  onWindowsOfGitHubOnly();
  const koffi = createRequire(import.meta.url)('koffi');
  const [ntdll, kernel32, advapi32] = ['ntdll.dll', 'kernel32.dll', 'advapi32.dll'].map((name) => koffi.load(name));
  const setInformation = ntdll.func('uint32_t NtSetSystemInformation(int, void *, uint32_t)');
  const openProcess = kernel32.func('intptr_t OpenProcess(uint32_t, int, uint32_t)');
  const closeHandle = kernel32.func('int CloseHandle(intptr_t)');
  const lastError = kernel32.func('uint32_t GetLastError()');
  const openToken = advapi32.func('int OpenProcessToken(intptr_t, uint32_t, _Out_ intptr_t *)');
  const findPrivilege = advapi32.func('int LookupPrivilegeValueW(intptr_t, str16, _Out_ void *)');
  const adjust = advapi32.func('int AdjustTokenPrivileges(intptr_t, int, void *, uint32_t, intptr_t, intptr_t)');

  const PROCESS_QUERY_INFORMATION = 0x0400;
  const own = openProcess(PROCESS_QUERY_INFORMATION, 0, process.pid);
  const token = [0];
  if (!openToken(own, TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, token)) throw new Error(`Windows gives no token (${lastError()})`);
  try {
    // One privilege: how many there are, its number in 8 bytes, and that it is on.
    const wanted = Buffer.alloc(16);
    const id = Buffer.alloc(8);
    if (!findPrivilege(0, PRIVILEGE, id)) throw new Error(`Windows does not know ${PRIVILEGE} (${lastError()})`);
    wanted.writeUInt32LE(1, 0);
    id.copy(wanted, 4);
    wanted.writeUInt32LE(SE_PRIVILEGE_ENABLED, 12);
    if (!adjust(token[0], 0, wanted, 0, 0, 0)) throw new Error(`Windows does not give ${PRIVILEGE} (${lastError()})`);
  } finally {
    closeHandle(token[0]);
    closeHandle(own);
  }
  for (const what of [WRITE_CHANGED, FORGET_UNUSED]) {
    const command = Buffer.alloc(4);
    command.writeInt32LE(what);
    // It answers with an error when the privilege is missing, so a refusal is noticed here.
    const status = setInformation(SYSTEM_MEMORY_LIST_INFORMATION, command, command.length);
    if (status !== 0) throw new Error(`Windows did not forget its files (step ${what}, 0x${status.toString(16)})`);
  }
}
