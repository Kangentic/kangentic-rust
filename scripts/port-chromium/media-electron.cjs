// The page of chromium_media_check in Electron, for the same answers from the original:
//   chromium_media_check <folder> serve          prints its address
//   electron scripts/port-chromium/media-electron.cjs <address> <folder for pictures>
// It is JavaScript because Electron loads it. It runs in the test container only, so nobody hears or sees it.
const { app, BrowserWindow } = require('electron');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const address = process.argv.find((word) => word.startsWith('http://127.0.0.1:'));
const pictures = process.argv.at(-1);
// Docker puts the first in every container, and `scripts/port-box/setup.sh` the second in the port's own.
if (!['/.dockerenv', '/etc/kangentic-port-box'].every((mark) => fs.existsSync(mark))) {
  console.error('media-electron: only in the test container: node scripts/port-box/chromium.mjs electron');
  process.exit(1);
}
app.commandLine.appendSwitch('mute-audio');
// The folder goes with the container. An Electron that ends still holds its files.
app.setPath('userData', fs.mkdtempSync(path.join(os.tmpdir(), 'media-electron-')));

app.whenReady().then(async () => {
  if (!address) throw new Error('name the address');
  console.log(`Electron ${process.versions.electron}, Chromium ${process.versions.chrome}`);
  // On the screen of the container, because a hidden window has no picture.
  const window = new BrowserWindow({ width: 416, height: 339, webPreferences: { backgroundThrottling: false } });
  await window.loadURL(address);
  for (const answer of await window.webContents.executeJavaScript('checkAll()', true)) console.log(JSON.stringify(answer));
  const said = [];
  window.webContents.session.on('will-download', (event, item) => { event.preventDefault(); said.push(`download ${item.getFilename()}`); });
  const names = await (await fetch(`${address}files`)).json();
  for (const name of names) {
    for (const [place, picture] of [[`look/${name}`, `${name}.png`], [name, `${name}-opened.png`]]) {
      said.length = 0;
      await window.loadURL(`${address}${place}`).then(() => said.push('loaded'), (error) => said.push(error.code));
      await new Promise((resolve) => { setTimeout(resolve, 1500); });
      console.log(`seen ${place}: ${said.join(', ')}`);
      fs.writeFileSync(path.join(pictures, picture), (await window.webContents.capturePage()).toPNG());
    }
  }
  app.exit(0);
}).catch((error) => {
  console.error(error);
  app.exit(1);
});
