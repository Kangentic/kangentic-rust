(async () => {
  try {
    const response = await fetch(new URL('project/canvas.json', document.baseURI), { credentials: 'same-origin', signal: AbortSignal.timeout(5000) });
    return response.ok ? await response.json() : null;
  } catch { return null; }
})()
