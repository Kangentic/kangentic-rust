() => {
  // Writes down every value that `data-diff-veil` has from now on. Each change also tells the value before it, and an element can come with
  // the attribute, so a value that was there for less than a frame is kept too.
  window.__veilSeen = [];
  const note = (value) => {
    if (value !== null && value !== undefined) window.__veilSeen.push(value);
  };
  new MutationObserver((changes) => {
    for (const change of changes) {
      if (change.type === 'attributes') {
        note(change.oldValue);
        note(change.target.getAttribute('data-diff-veil'));
      }
      for (const node of change.addedNodes) {
        if (node.nodeType !== Node.ELEMENT_NODE) continue;
        note(node.getAttribute('data-diff-veil'));
        for (const inner of node.querySelectorAll('[data-diff-veil]')) note(inner.getAttribute('data-diff-veil'));
      }
    }
  }).observe(document, {
    subtree: true, childList: true, attributes: true, attributeFilter: ['data-diff-veil'], attributeOldValue: true,
  });
}
