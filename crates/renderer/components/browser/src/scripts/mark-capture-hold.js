(function () {
  window.__kangenticMarkCaptureHolds = (window.__kangenticMarkCaptureHolds || 0) + 1;
  var outline = document.querySelector('[data-kangentic-inspector]');
  if (!outline) return true;
  outline.remove();
  return new Promise(function (resolve) {
    var done = false;
    var finish = function () { if (!done) { done = true; resolve(true); } };
    requestAnimationFrame(function () { requestAnimationFrame(finish); });
    setTimeout(finish, 250);
  });
})();
