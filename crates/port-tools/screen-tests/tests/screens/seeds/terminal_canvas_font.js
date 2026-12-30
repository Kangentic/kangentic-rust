// Writes down each font the page gives a canvas, and what the canvas made of it. Then a project with one running session, whose
// terminal has letters of 17 pixels.
(() => {
  const fonts = [];
  window.__givenFonts = fonts;
  const font = Object.getOwnPropertyDescriptor(CanvasRenderingContext2D.prototype, 'font');
  if (!font?.get || !font.set) throw new Error('A canvas has no font to watch');
  Object.defineProperty(CanvasRenderingContext2D.prototype, 'font', {
    ...font,
    set(given) {
      font.set.call(this, given);
      fonts.push({ given, taken: font.get.call(this) });
    },
  });
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.projects.push({
      id: 'proj-canvas-font', name: 'Canvas Font', path: '/mock/canvas-font', github_url: null,
      default_agent: 'claude', last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: `lane-canvas-font-${position}`, position, created_at: now });
    });
    state.sessions.push({
      id: 'sess-canvas-font', taskId: 'task-canvas-font', projectId: 'proj-canvas-font', pid: 7001,
      status: 'running', shell: 'bash', cwd: '/mock/canvas-font', startedAt: now, exitCode: null,
    });
    state.config.terminal.fontSize = 17;
    return { currentProjectId: 'proj-canvas-font' };
  });
  window.__mockFirstOutputSessions = { 'sess-canvas-font': true };
})();
