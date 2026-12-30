(() => {
  // Looks after each change of the page, so what was there for a moment only is kept too.
  const record = {
    spinnerLessWrapper: {},
    spinnerInsideWrapper: {},
    sawPulsingBar: false,
    sawValueUpdateClass: false,
  };
  window.__domRecord = record;
  const id = 'workflows-loading';
  const scan = () => {
    const wrapper = document.querySelector(`[data-testid="${id}"]`);
    if (wrapper?.querySelector('svg.animate-spin')) record.spinnerInsideWrapper[id] = true;
    else if (wrapper && !record.spinnerInsideWrapper[id]) record.spinnerLessWrapper[id] = true;
    if (document.querySelector('[class*="animate-pulse"]')) record.sawPulsingBar = true;
    if (document.querySelector('[data-testid$="-value"].animate-value-update')) record.sawValueUpdateClass = true;
  };
  new MutationObserver(scan).observe(document, {
    childList: true, subtree: true, attributes: true, attributeFilter: ['class'],
  });
})();
