// Writes down every `data-diff-state` that the diff has, each with the line where the first change of the diff on screen begins, or -1.
// So a test can tell later whether the state was ever that of the file before.
(() => {
  const log = [];
  window.__diffStateLog = log;
  new MutationObserver(() => {
    const area = document.querySelector('[data-testid="diff-editor-area"]');
    if (!area) return;
    const state = area.getAttribute('data-diff-state');
    if (log.length > 0 && log[log.length - 1].state === state) return;
    const change = window.__monaco?.editor.getDiffEditors()[0]?.getLineChanges()?.[0];
    log.push({ state, change_line: change?.modifiedStartLineNumber ?? -1 });
  }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-diff-state'] });
})();
