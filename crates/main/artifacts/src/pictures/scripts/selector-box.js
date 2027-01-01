(() => {
    let element;
    try { element = document.querySelector(SELECTOR); } catch { return 'invalid'; }
    if (!element) return null;
    const box = element.getBoundingClientRect();
    return [box.left, box.top, box.width, box.height];
  })()
