// Makes the page the window of its own that a task was moved into, and counts what it asks of the system's window.
window.electronAPI.popOut.descriptor = { kind: 'task-detail', params: ${PARAMS} };
window.__windowCloses = 0;
window.__windowMaximizes = 0;
window.__windowMinimizes = 0;
window.electronAPI.window.close = () => { window.__windowCloses += 1; };
window.electronAPI.window.maximize = () => { window.__windowMaximizes += 1; };
window.electronAPI.window.minimize = () => { window.__windowMinimizes += 1; };
