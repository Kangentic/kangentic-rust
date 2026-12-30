// A task with an agent. A test has no page inside a pane, so `__playGuest` makes the pane's element answer as one would. A click in
// Mark mode asks what is under it, and gets the next of the picks that a test has lined up.
(() => {
  const projectId = 'proj-browser-annotations';
  const taskId = 'task-browser-annotations';
  const sessionId = 'sess-browser-annotations';
  const path = '/mock/browser-annotations-test';
  const url = 'http://localhost:5173/';
  const picture =
    'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.projects.push({
      id: projectId, name: 'Browser Annotations Test', path, github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now,
    });
    state.projectConfigs[path] = { browser: { enabled: true } };
    const laneIds = {};
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      const id = `lane-an-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
      laneIds[lane.name] = id;
      state.swimlanes.push({ ...lane, id, position, created_at: now });
    });
    state.sessions.push({
      id: sessionId, taskId, projectId, pid: 9997, status: 'running', shell: 'bash', cwd: path,
      startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id: taskId, title: 'Annotations Browser Task', description: 'Drives the annotations composer',
      swimlane_id: laneIds['Code Review'], position: 0, agent: 'claude', session_id: sessionId, worktree_path: null,
      branch_name: null, pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
      created_at: now, updated_at: now,
    });
    return { currentProjectId: projectId };
  });

  const picks = [];
  const fingerprint = ({ selector, name }) => ({
    selector, tagName: 'BUTTON', classes: [], role: 'button', accessibleName: name,
    rect: { x: 10, y: 10, width: 80, height: 30 }, computedStyles: {}, outerHTML: '', ancestors: [],
  });
  window.__queuePick = (pick) => { picks.push(pick); };
  window.__pendingPicks = () => picks.length;
  window.__playGuest = () => {
    const webview = document.querySelector('[data-testid="browser-webview"]');
    if (!webview) throw new Error('the pane has no page');
    Object.assign(webview, {
      getURL: () => url,
      canGoBack: () => false,
      canGoForward: () => false,
      capturePage: () => Promise.resolve({ toDataURL: () => picture, getSize: () => ({ width: 1, height: 1 }) }),
      executeJavaScript: (code) => {
        if (code.includes('captureFingerprint(el) : null')) {
          const pick = picks.shift();
          return Promise.resolve(pick ? fingerprint(pick) : null);
        }
        if (code.includes('.nextBadgeClick()')) return new Promise(() => undefined);
        if (code.includes('.render(')) {
          return Promise.resolve({ scrollX: 0, scrollY: 0, width: 800, height: 600, url, items: {} });
        }
        if (code.includes('.scroll()')) return Promise.resolve({ x: 0, y: 0 });
        return Promise.resolve('');
      },
    });
  };
})();
