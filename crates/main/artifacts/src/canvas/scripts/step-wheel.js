(() => {
  const wheel = WHEEL;
  let element;
  if (wheel.selector !== undefined) {
    try { element = document.querySelector(wheel.selector); } catch { return 'invalid'; }
    if (!element) return 'missing';
  } else {
    element = document.elementFromPoint(innerWidth / 2, Math.min(innerHeight, document.documentElement.clientHeight) / 2) ?? document.documentElement;
  }
  const box = element.getBoundingClientRect();
  const sideways = wheel.shiftKey && wheel.deltaX === 0;
  const deltaX = sideways ? wheel.deltaY : wheel.deltaX;
  const deltaY = sideways ? 0 : wheel.deltaY;
  const event = new WheelEvent('wheel', { bubbles: true, cancelable: true, composed: true, view: window, clientX: box.left + box.width / 2, clientY: box.top + box.height / 2, deltaX: wheel.deltaX, deltaY: wheel.deltaY, deltaMode: 0, shiftKey: wheel.shiftKey });
  if (!element.dispatchEvent(event)) return 'ok';
  const scrolls = (node) => {
    const style = getComputedStyle(node);
    return (deltaY !== 0 && /(auto|scroll)/.test(style.overflowY) && node.scrollHeight > node.clientHeight)
      || (deltaX !== 0 && /(auto|scroll)/.test(style.overflowX) && node.scrollWidth > node.clientWidth);
  };
  let target = element;
  while (target && target !== document.documentElement && !scrolls(target)) target = target.parentElement;
  (target && target !== document.documentElement ? target : (document.scrollingElement ?? document.documentElement)).scrollBy({ left: deltaX, top: deltaY, behavior: 'instant' });
  return 'ok';
})()
