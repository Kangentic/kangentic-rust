const kitPicks = /*selectors*/;
  kitPicks.forEach((selector, index) => { let node = null; try { node = inCopy(selector)[0] || null; } catch {} if (node) { const marks = node.getAttribute('data-kng-fragment'); node.setAttribute('data-kng-fragment', marks ? marks + ' ' + index : String(index)); } });
