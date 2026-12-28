  var outline = document.querySelector('[data-kangentic-inspector]');
  if (window.__kangenticMarkCaptureHolds > 0) {
    if (outline) outline.remove();
    return;
  }
  var el = elementAtPoint(POINT);
  if (!el) {
    if (outline) outline.remove();
    return;
  }
  if (!outline) {
    outline = document.createElement('div');
    outline.setAttribute('data-kangentic-inspector', '1');
    outline.style.cssText = [
      'position:fixed',
      'pointer-events:none',
      'z-index:2147483647',
      'border:2px solid #ff3b3b',
      'background:rgba(255,59,59,0.12)',
      'box-sizing:border-box',
      'transition:top 30ms ease-out,left 30ms ease-out,width 30ms ease-out,height 30ms ease-out',
    ].join(';');
    document.documentElement.appendChild(outline);
  }
  var rect = el.getBoundingClientRect();
  outline.style.top = rect.top + 'px';
  outline.style.left = rect.left + 'px';
  outline.style.width = rect.width + 'px';
  outline.style.height = rect.height + 'px';
})();
