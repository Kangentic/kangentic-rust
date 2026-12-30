// The agent is on screen already and has said something. The panel below the board opens a terminal as soon as the board is there, so this
// has to be true before the app begins.
window.electronAPI.sessions.getScrollback = () => Promise.resolve('INIT-TIMING-TRACE-FRAME\r\n');
window.electronAPI.sessions.getFirstOutput = () => Promise.resolve({ 'session-one': true });
