  inCopy('[data-dc-editor-overlay-root], [data-dc-editor-overlay], [data-dc-editor-drag-proxy]').forEach((node) => { if (!node.querySelector('.sc-host')) node.remove(); });
  inCopy('[data-dc-editor-editing]').forEach((node) => node.removeAttribute('contenteditable'));
  for (const node of [clone, ...inCopy('*')]) {
    for (const name of node.getAttributeNames()) { if (/^data-dc-(editor-|dragging$|drag-follower$)/.test(name)) node.removeAttribute(name); }
  }
  for (const name of Array.from(clone.style)) { if (/^--dc-(editor-|chrome-unit$)/.test(name)) clone.style.removeProperty(name); }
