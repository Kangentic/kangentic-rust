// The date of a page in the ways a page can read it, and what rang.
({
  now: Date.now(),
  day: new Date().toISOString(),
  words: Date().includes('2026'),
  shown: new Intl.DateTimeFormat('en-US', { timeZone: 'UTC', dateStyle: 'short', timeStyle: 'medium' }).format(),
  since: performance.now(),
  began: performance.timeOrigin,
  rang: window.rang ?? null,
})
