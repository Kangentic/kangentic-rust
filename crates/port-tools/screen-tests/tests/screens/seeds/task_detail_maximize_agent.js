({ session, isFullScreen }) => {
  // An agent that answers each new size as one does behind the console of Windows. After 30 ms the console draws a few lines of its own on
  // an empty screen, and after 130 ms the agent's whole frame is there, sent as one piece.
  const lines = (cols, rows) => {
    let screen = '';
    for (let row = 0; row < rows - 1; row += 1) screen += `${`${cols}x${rows} row ${row} `.padEnd(cols - 2, '.')}\r\n`;
    return screen;
  };
  // Two lines at the top, the box to type into at the bottom, and nothing between them.
  const banner = (cols, rows) => [
    '\x1b[1;1HClaude Code v2.1.310 banner line one',
    '\x1b[2;1HHaiku with low effort banner line two',
    `\x1b[${rows - 3};1H${'='.repeat(cols - 1)}`,
    `\x1b[${rows - 2};1H> type here, the input box`,
    `\x1b[${rows - 1};1H${'='.repeat(cols - 1)}`,
    `\x1b[${rows};1H>> accept edits on`,
  ].join('');
  const draw = isFullScreen ? banner : lines;
  const frame = (cols, rows) => `\x1b[?2026h\x1b[H\x1b[2J${draw(cols, rows)}\x1b[?25l\x1b[?2026l`;
  const early = isFullScreen ? '\x1b[H\x1b[2Jredraw\r\n' : '\x1b[H\x1b[2Jredraw 1\r\nredraw 2\r\nredraw 3\r\n';

  const { sessions } = window.electronAPI;
  const { resize } = sessions;
  sessions.resize = (id, cols, rows) => {
    if (id === session) {
      setTimeout(() => window.__mockFireSessionData(id, early), 30);
      setTimeout(() => window.__mockFireSessionData(id, frame(cols, rows)), 130);
    }
    return resize(id, cols, rows);
  };
  if (isFullScreen) {
    const grid = window.__kangenticTerminalGridRows(session)[0];
    window.__mockFireSessionData(session, frame(grid.cols, grid.viewportRows.length));
  }
}
