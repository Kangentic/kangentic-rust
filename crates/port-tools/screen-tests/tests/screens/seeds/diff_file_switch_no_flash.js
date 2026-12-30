// While `__diffFramesOn` is true, writes down what each frame draws of the new side of the diff.
//
// The browser calls a ResizeObserver after every animation frame callback and before it paints, so what is read there is what the frame
// draws. An element that gets another size in each frame makes it run. Read in the callback of a frame itself, the lines would be those
// from before the editor has drawn.
(() => {
  window.__diffFrames = [];
  window.__diffFramesOn = false;
  const read = () => {
    if (!window.__diffFramesOn) return;
    const area = document.querySelector('[data-testid="diff-editor-area"]');
    const editor = area?.querySelector('.monaco-diff-editor') ?? null;
    const side = editor?.querySelector('.editor.modified') ?? null;
    const lines = [...(side?.querySelectorAll('.view-line') ?? [])]
      .map((line) => ({ top: line.getBoundingClientRect().top, text: line.textContent }));
    const topmost = lines.reduce((best, line) => (best === null || line.top < best.top ? line : best), null);
    let drawn = editor !== null;
    for (let node = editor; drawn && node && node !== document.body; node = node.parentElement) {
      const style = getComputedStyle(node);
      if (style.opacity === '0' || style.visibility === 'hidden' || style.display === 'none') drawn = false;
    }
    window.__diffFrames.push({
      veil: area?.querySelector('[data-diff-veil]')?.getAttribute('data-diff-veil') ?? null,
      state: area?.getAttribute('data-diff-state') ?? null,
      drawn,
      picture: [
        lines.length,
        topmost?.text ?? '',
        area?.querySelectorAll('.diff-hidden-lines').length ?? 0,
        side?.querySelectorAll('.line-insert, .char-insert').length ?? 0,
      ].join(' | '),
    });
  };
  let probe = null;
  const tick = () => {
    if (probe === null && document.body) {
      probe = document.createElement('div');
      probe.style.cssText = 'position:fixed;left:-10px;top:-10px;height:1px;width:1px;pointer-events:none';
      document.body.appendChild(probe);
      new ResizeObserver(read).observe(probe);
    }
    if (probe !== null) probe.style.width = probe.style.width === '1px' ? '2px' : '1px';
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
})();
