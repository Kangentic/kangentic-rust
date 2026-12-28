(async () => {
  if (document.scripts.length > 1 || document.querySelector('iframe, frame, object, embed, video')) return false;
  await document.fonts.ready;
  await Promise.allSettled([...document.images].map((image) => image.decode()));
  await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  return true;
})()
