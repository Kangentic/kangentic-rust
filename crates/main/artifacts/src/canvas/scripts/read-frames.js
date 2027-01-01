Array.from(document.querySelectorAll('#layer > .board:not(.board-beside) iframe')).map((frame) => ({
  address: frame.src,
  height: parseFloat(frame.style.height) || 0,
}))
