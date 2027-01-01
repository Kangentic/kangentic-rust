/**
 * Loaded into the Electron build with `electron -r`, so src/ stays untouched. Its terminal host then starts with
 * `electron-played-terminals.cjs`, whose terminals are no programs. So Electron can be measured beside many busy agents on a
 * computer where no agent may start, as the port is with `host_replay`.
 */
const path = require('node:path');
const { utilityProcess } = require('electron');

const startProcess = utilityProcess.fork.bind(utilityProcess);

utilityProcess.fork = function forkPlayed(file, ...rest) {
  if (path.basename(file) !== 'pty-host.js') return startProcess(file, ...rest);
  process.env.PORT_BENCH_TERMINAL_HOST = file;
  return startProcess(path.join(__dirname, 'electron-played-terminals.cjs'), ...rest);
};
