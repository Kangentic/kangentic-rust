Promise.all([...document.querySelectorAll('video')].map((video) => {
  video.controls = false;
  if (video.readyState >= 2 || video.error || video.preload === 'none' || video.networkState === 0 || video.networkState === 3) return null;
  return new Promise((resolve) => { for (const event of ['loadeddata', 'error']) video.addEventListener(event, () => resolve(null), { once: true }); });
})).then(() => true)
