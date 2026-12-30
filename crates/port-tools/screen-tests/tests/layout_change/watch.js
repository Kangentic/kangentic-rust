({ selector, hold }) => {
  // Marks each frame with what the terminals in the scope do, and keeps the browser drawing.
  const scope = document.querySelector(selector);
  if (!scope) throw new Error(`no ${selector}`);
  const corner = (testId, style) => {
    const element = document.createElement('div');
    element.dataset.testid = testId;
    element.style.cssText = `position:fixed;top:0;z-index:2147483647;pointer-events:none;${style}`;
    document.body.appendChild(element);
    return element;
  };
  // A page that stands still makes no frames, and a held picture could not be seen. So a dot in the corner never stops changing.
  const pump = corner('layout-change-frame-pump', 'left:0;width:4px;height:4px;background:#fff');
  let lit = false;
  const next = () => {
    if (!pump.isConnected) return;
    lit = !lit;
    pump.style.background = lit ? '#fff' : '#000';
    requestAnimationFrame(next);
  };
  requestAnimationFrame(next);
  // The time of a frame and the clock of the page cannot be compared, so the hold is painted into the frame itself: black before one,
  // white while a terminal holds its frame, dark gray once all have drawn. The observer runs before the next paint, so the marker and
  // the terminals always belong together.
  const marker = corner('layout-change-hold-marker', 'left:12px;width:40px;height:12px;background:#000');
  const times = { held: null, drawn: null };
  window.__layoutChangeTimes = times;
  new MutationObserver(() => {
    const holding = scope.querySelectorAll(`[${hold}]`).length;
    marker.style.background = holding > 0 ? '#fff' : times.held !== null ? '#4d4d4d' : '#000';
    if (holding > 0 && times.held === null) times.held = Date.now();
    if (holding > 0) times.drawn = null;
    else if (times.held !== null) times.drawn = Date.now();
  }).observe(scope, { subtree: true, attributes: true, attributeFilter: [hold] });
}
