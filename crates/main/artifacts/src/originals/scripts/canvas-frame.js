(() => {
  let file = null;
  try { file = window.frameElement?.closest('[data-mega-artboard]')?.getAttribute('data-mega-artboard') ?? null; } catch {}
  if (!file) return null;
  const root = document.getElementById('dc-root');
  const drawn = document.readyState === 'complete' && !document.querySelector('x-dc')
    && (root ? root.querySelector('.sc-host > *, :scope > :not(.sc-host)') !== null : (document.body?.childElementCount ?? 0) > 0);
  return { file, drawn };
})()
