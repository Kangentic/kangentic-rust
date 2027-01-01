/**
 * Loaded into the Electron build with `electron -r`, so src/ stays untouched. Its terminal host then starts with
 * `electron-played-terminals.cjs`, whose terminals are no programs. So Electron can be measured beside many busy agents on a
 * computer where no agent may start, as the port is with `host_replay`.
 *
 * After five crashes of its host Electron runs the terminals in its main process. Those would be real shells, so here they start nothing.
 */
const Module = require('node:module');
const path = require('node:path');
const { utilityProcess } = require('electron');

const startProcess = utilityProcess.fork.bind(utilityProcess);

utilityProcess.fork = function forkPlayed(file, ...rest) {
  if (path.basename(file) !== 'pty-host.js') return startProcess(file, ...rest);
  process.env.PORT_BENCH_TERMINAL_HOST = file;
  return startProcess(path.join(__dirname, 'electron-played-terminals.cjs'), ...rest);
};

const noTerminals = { spawn: () => { throw new Error('the played terminal host is gone, and no real terminal starts in its place'); } };
/** `require` asks for the name, and `import()` for the file that the name leads to. */
const isNodePty = (request) => request === 'node-pty' || /[\\/]node-pty[\\/]lib[\\/]index\.js$/.test(request);
const load = Module._load;
Module._load = function loadNoTerminals(request, ...rest) {
  return isNodePty(request) ? noTerminals : load.call(this, request, ...rest);
};
