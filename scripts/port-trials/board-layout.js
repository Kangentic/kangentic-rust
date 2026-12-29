// Runs in a page that shows the board, the original's or the port's, and answers the box, the lines of text
// and the computed style of every element in it. `window.layoutRoot` names another screen's selector. `cargo run -p kangentic-ui-kit --example look` compares two
// answers. JavaScript, because a page takes nothing else.
(async () => {
  // The web demo's own fonts, and its stop to all motion. The app itself has neither.
  for (const style of document.querySelectorAll('style')) {
    if (/--font-sans: 'Kangentic Demo|animation-duration: 0s/.test(style.textContent)) style.remove();
  }
  document.documentElement.classList.remove('no-motion');
  await document.fonts.ready;
  await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const root = document.querySelector(window.layoutRoot ?? '[data-board-lanes]');
  const origin = root.getBoundingClientRect();
  const round = (value) => Math.round(value * 100) / 100;
  const box = (rect) => [rect.left - origin.left, rect.top - origin.top, rect.width, rect.height].map(round);
  // Follow from the box, which is compared by itself.
  const skipped = /^(width|height|inline-size|block-size|perspective-origin|transform-origin)$/;
  const plain = {};
  for (const name of getComputedStyle(document.body)) plain[name] = getComputedStyle(document.body).getPropertyValue(name);
  const elements = [];
  // `window.layoutWithout` names what is drawn in another way by intent. Its inside is left out.
  const inside = window.layoutWithout ? new Set(root.querySelectorAll(`:is(${window.layoutWithout}) *`)) : new Set();
  for (const element of [root, ...root.querySelectorAll('*')].filter((one) => !inside.has(one))) {
    const computed = getComputedStyle(element);
    const style = {};
    for (const name of computed) {
      const value = computed.getPropertyValue(name);
      if (!skipped.test(name) && value !== plain[name]) style[name] = value;
    }
    const lines = [];
    for (const node of element.childNodes) {
      if (node.nodeType !== Node.TEXT_NODE || !node.data.trim()) continue;
      const range = document.createRange();
      range.selectNodeContents(node);
      for (const [left, top, width, height] of [...range.getClientRects()].map(box)) {
        // React writes `#{number}` as two texts. They are one line.
        const last = lines.at(-1);
        if (last && last[1] === top && Math.abs(last[0] + last[2] - left) < 0.02) last[2] = round(left + width - last[0]);
        else lines.push([left, top, width, height]);
      }
    }
    elements.push({ tag: element.tagName.toLowerCase(), class: element.getAttribute('class') ?? '', box: box(element.getBoundingClientRect()), lines, style });
  }
  return JSON.stringify({ size: [innerWidth, innerHeight, devicePixelRatio], body: plain, elements });
})()
