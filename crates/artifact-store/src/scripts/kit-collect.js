const pickedNodes = kitPicks.map((selector, index) => inCopy('[data-kng-fragment~="' + index + '"]')[0] || null);
  pickedNodes.forEach((node) => { if (node) node.removeAttribute('data-kng-fragment'); });
  const fragments = pickedNodes.map((node) => (node ? node.outerHTML : null));
