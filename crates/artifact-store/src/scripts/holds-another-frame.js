(() => {
  if (document.title.trim() !== "Claude User Content") return false;
  const frames = [...document.querySelectorAll('iframe')];
  if (frames.length === 0 || document.body.innerText.trim() !== '') return false;
  const drawn = [...document.querySelectorAll('svg, canvas, img, video, audio, input, button, textarea, select')];
  if (drawn.some((element) => element.getClientRects().length > 0)) return false;
  if (frames.length > 1 || !frames[0].hasAttribute('srcdoc')) return true;
  const box = frames[0].getBoundingClientRect();
  return box.width < innerWidth * 0.9 || box.height < innerHeight * 0.9;
})()
