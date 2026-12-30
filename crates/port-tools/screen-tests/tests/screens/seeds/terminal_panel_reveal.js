(() => {
  // A second project without a task, to switch to and back.
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.projects.push({
      id: 'project-two', name: 'Other app', path: '/mock/other-app', github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now,
    });
  });

  const TERMINAL = '[data-testid="terminal-session-pane"]';
  // What the tests do with the panel in one go, so that no frame is drawn in between.
  window.__panel = {
    element() {
      const element = document.querySelector('[data-testid="terminal-panel-container"]');
      if (!element) throw new Error('there is no terminal panel');
      return element;
    },
    isCollapsed() {
      return JSON.parse(window.__panel.element().dataset.collapsed);
    },
    // The change of its height that runs now.
    slide() {
      const slide = window.__panel.element().getAnimations().find((one) => one.transitionProperty === 'height');
      return slide ?? null;
    },
    // Presses "Expand" or "Collapse". Whoever awaits it lets the app draw that, and no frame.
    press(name) {
      const button = document.querySelector(`button[aria-label="${name} terminal panel"]`);
      if (!button) throw new Error(`there is no button to ${name}`);
      button.click();
      return Promise.resolve();
    },
    // Calls this for each terminal that comes into the panel, before the next frame. One can come inside of another new element.
    onTerminal(tell) {
      const holdsOne = (node) => node instanceof Element && (node.matches(TERMINAL) || node.querySelector(TERMINAL) !== null);
      const observer = new MutationObserver((records) => {
        records.flatMap((record) => [...record.addedNodes]).filter(holdsOne).forEach(() => tell());
      });
      observer.observe(window.__panel.element(), { childList: true, subtree: true });
    },
    // Notes in `window.__hasSlid` whether its height slides from now on.
    watchSlide() {
      const element = window.__panel.element();
      window.__hasSlid = false;
      element.addEventListener('transitionrun', (event) => {
        if (event.target === element && event.propertyName === 'height') window.__hasSlid = true;
      });
    },
  };
})();
