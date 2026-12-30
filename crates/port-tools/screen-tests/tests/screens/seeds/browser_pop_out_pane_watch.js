// Keeps what the window ever showed, from before its first frame. A wrong text that stays for one frame counts too.
(() => {
  const noSession = 'No active session for this task';
  const texts = [noSession, 'No changes on this branch'];
  // Each empty text that was there once.
  window.__sawEmptyText = [];
  // What the browser's window went through: `loading`, `empty` and `pane`, each time it changed.
  window.__browserStates = [];
  const stateOf = (body, text) => {
    if (body.querySelector('[data-testid="popout-browser-loading"]')) return 'loading';
    if (text.includes(noSession)) return 'empty';
    return body.querySelector('[data-testid="browser-webview"]') ? 'pane' : null;
  };
  const look = () => {
    const { body } = document;
    if (!body) return;
    const text = body.textContent ?? '';
    for (const one of texts) {
      if (text.includes(one) && !window.__sawEmptyText.includes(one)) window.__sawEmptyText.push(one);
    }
    const state = stateOf(body, text);
    if (state && state !== window.__browserStates.at(-1)) window.__browserStates.push(state);
  };
  new MutationObserver(look).observe(document, { childList: true, subtree: true, characterData: true });
})();
