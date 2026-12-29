(() => {
  const heard = [];
  for (const kind of ['mousedown', 'mouseup', 'click', 'dblclick', 'contextmenu', 'mouseover']) {
    document.addEventListener(kind, (event) => {
      const target = event.composedPath()[0];
      if (kind === 'mouseover') {
        // The way there depends on where the pointer was. Only its end counts.
        heard.over = target.id || target.localName;
        return;
      }
      const box = target.getBoundingClientRect();
      heard.push([kind, target.id || target.localName, event.button, event.detail, Math.round(event.clientX - box.x), Math.round(event.clientY - box.y)]);
    }, true);
  }
  window.told = () => ({ heard: [...heard], over: heard.over ?? null, scrolled: Math.round(scrollY), box: Math.round(document.getElementById('box').scrollTop) });
})();
