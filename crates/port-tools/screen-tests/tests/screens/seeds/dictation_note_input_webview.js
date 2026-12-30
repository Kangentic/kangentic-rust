(webview, picture) => {
  const guest = { probe: null, scripts: [], canGoBack: false, canGoForward: false, steps: [] };
  Object.assign(webview, {
    __guest: guest,
    capturePage: async () => ({ toDataURL: () => picture, getSize: () => ({ width: 1, height: 1 }) }),
    // The script that writes also names the active element, so it is looked for first. All others get an empty answer.
    executeJavaScript: async (script) => {
      guest.scripts.push(script);
      if (script.includes('value, caret, previousLength')) return true;
      return script.includes('document.activeElement') ? guest.probe ?? '' : '';
    },
    getURL: () => 'http://localhost:5173/',
    canGoBack: () => guest.canGoBack,
    canGoForward: () => guest.canGoForward,
    goBack: () => { guest.steps.push('goBack'); },
    goForward: () => { guest.steps.push('goForward'); },
    // A plain browser does not know the element, and gives it no focus without this.
    tabIndex: -1,
  });
}
