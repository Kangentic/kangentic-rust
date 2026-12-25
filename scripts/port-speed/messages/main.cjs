// The original's way between its two processes, for the part `core-link`: ipcMain.handle and webContents.send to a page
// behind a preload with a context bridge, as src/main/index.ts sets it up. Its window is never shown, and its data
// folder is the throwaway one it is given.
const fs = require('node:fs');
const path = require('node:path');
const { app, BrowserWindow, ipcMain } = require('electron');

const [folder, home, root, cyclesPerMicrosecond] = process.argv.slice(-4);
app.setPath('userData', path.join(home, 'electron'));
app.disableHardwareAcceleration();

/** Reads the microseconds these processes ran. Elsewhere than on Windows it is the clock on the wall, as in ../kit.ts. */
function processorTimeOf(pids) {
  if (process.platform !== 'win32') return () => performance.now() * 1000;
  const kernel32 = require(path.join(root, 'node_modules/koffi')).load('kernel32.dll');
  const openProcess = kernel32.func('intptr_t OpenProcess(uint32_t, int, uint32_t)');
  const cyclesOf = kernel32.func('int QueryProcessCycleTime(intptr_t, void *)');
  const QUERY_LIMITED_INFORMATION = 0x1000;
  const cycles = Buffer.alloc(8);
  const processes = pids.map((pid) => openProcess(QUERY_LIMITED_INFORMATION, 0, pid));
  return () => processes.reduce((total, handle) => { cyclesOf(handle, cycles); return total + Number(cycles.readBigUInt64LE(0)) / Number(cyclesPerMicrosecond); }, 0);
}

app.whenReady().then(async () => {
  const tasks = JSON.parse(fs.readFileSync(path.join(folder, 'tasks.json'), 'utf8'));
  const window = new BrowserWindow({ show: false, focusable: false, webPreferences: { preload: path.join(__dirname, 'preload.cjs'), contextIsolation: true, sandbox: true, backgroundThrottling: false } });
  await window.loadURL('data:text/html,<title>messages</title>');
  // Both processes, because the work is on both sides.
  const processorTime = processorTimeOf([process.pid, window.webContents.getOSProcessId()]);

  ipcMain.handle('small', (_event, id) => ({ id, isKnown: true }));
  ipcMain.handle('tasks', () => tasks);
  let heard;
  ipcMain.on('heard', (_event, length) => heard(length));
  const page = (code) => window.webContents.executeJavaScript(code);
  const push = (value) => new Promise((resolve) => { heard = resolve; window.webContents.send('pushed', value); });

  const cases = [
    ['ask a small question', 2000, (times) => page(`(async () => { let last; for (let index = 0; index < ${times}; index += 1) last = await window.api.small('task-7'); return JSON.stringify(last).length; })()`)],
    ['ask for 2,000 tasks', 12, (times) => page(`(async () => { let last; for (let index = 0; index < ${times}; index += 1) last = await window.api.tasks(); return JSON.stringify(last).length; })()`)],
    ['tell a window of one task', 1000, async (times) => { let last; for (let index = 0; index < times; index += 1) last = await push([tasks[7]]); return last; }],
    ['tell a window of 2,000 tasks', 12, async (times) => { let last; for (let index = 0; index < times; index += 1) last = await push(tasks); return last; }],
  ];
  for (const [name, times, run] of cases) {
    await run(times);
    const before = processorTime();
    const started = performance.now();
    const answer = await run(times);
    const wall = performance.now() - started;
    const processor = processorTime() - before;
    process.stdout.write(`@speed ${JSON.stringify({ name, times, processor: processor / times, wall: (wall * 1000) / times, bytes: null, answer: String(answer) })}\n`);
  }
  app.exit(0);
}).catch((error) => { console.error(error); app.exit(1); });
