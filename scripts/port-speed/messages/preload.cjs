// See main.cjs. A push goes through the bridge to a listener of the page, which says how much it got.
const { contextBridge, ipcRenderer, webFrame } = require('electron');

let listener = () => 0;
contextBridge.exposeInMainWorld('api', {
  small: (id) => ipcRenderer.invoke('small', id),
  tasks: () => ipcRenderer.invoke('tasks'),
  onPushed: (callback) => { listener = callback; },
});
ipcRenderer.on('pushed', (_event, value) => ipcRenderer.send('heard', listener(value)));
webFrame.executeJavaScript('window.api.onPushed((value) => value.length)');
