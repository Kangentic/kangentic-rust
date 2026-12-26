// Electron's side of window-secrets.mjs, with the calls that src/main/boards/shared/auth.ts makes:
//
//   electron electron-secrets.cjs seal <app> <file> <text>
//   electron electron-secrets.cjs open <app> <file>
//
// JavaScript, because Electron loads it as its main script.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { app, safeStorage } = require('electron');

const [what, name, file, text] = process.argv.slice(process.argv.findIndex((word) => word.endsWith('electron-secrets.cjs')) + 1);
app.setName(name);
app.setPath('userData', fs.mkdtempSync(path.join(os.tmpdir(), 'electron-secrets-')));
app.whenReady().then(async () => {
  if (!(await safeStorage.isAsyncEncryptionAvailable())) throw new Error('Electron says that it cannot encrypt here');
  if (what === 'seal') {
    fs.writeFileSync(file, await safeStorage.encryptStringAsync(text));
  } else {
    const { result } = await safeStorage.decryptStringAsync(fs.readFileSync(file));
    fs.writeFileSync(`${file}.text`, result);
  }
  app.exit(0);
}).catch((error) => {
  console.error(error);
  app.exit(1);
});
