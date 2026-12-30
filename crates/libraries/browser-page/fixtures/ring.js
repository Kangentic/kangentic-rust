// Sets one timer of each kind, and writes down when it rings, by the date and by the time since the page began.
window.rang = [];
const ring = (name) => window.rang.push([name, Date.now(), performance.now()]);
setTimeout(ring, 1000, 'timeout');
setTimeout(ring, 0, 'at once');
setInterval(ring, 400, 'interval');
requestAnimationFrame(() => ring('frame'));
requestIdleCallback(() => ring('idle'));
clearTimeout(setTimeout(ring, 500, 'taken back'));
clearInterval(setInterval(ring, 100, 'taken back'));
setTimeout(() => { ring('outer'); setTimeout(ring, 50, 'inner'); }, 200);
