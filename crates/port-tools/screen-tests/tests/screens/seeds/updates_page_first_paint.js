// Writes down what the page drew before it drew the Updates page.
(() => {
  const paintedFirst = { board: false, taskWindow: false };
  window.__paintedFirst = paintedFirst;
  new MutationObserver(() => {
    if (document.querySelector('[data-testid="updates-page"]')) return;
    if (document.querySelector('[data-swimlane-name]')) paintedFirst.board = true;
    if (document.querySelector('[data-testid^="window-frame-"]')) paintedFirst.taskWindow = true;
  }).observe(document, { childList: true, subtree: true });
})();
