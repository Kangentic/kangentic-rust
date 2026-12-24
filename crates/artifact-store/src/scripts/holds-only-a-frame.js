(() => {
  const frame = document.querySelector('iframe');
  if (!frame || document.body.innerText.trim() !== '') return false;
  const box = frame.getBoundingClientRect();
  return box.width >= innerWidth * 0.9 && box.height >= innerHeight * 0.9;
})()
