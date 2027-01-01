Array.from(document.querySelectorAll('[data-mega-artboard]')).map((board) => ({
  file: board.getAttribute('data-mega-artboard') || '',
  title: board.querySelector('[data-mega-title]')?.getAttribute('data-mega-title') || '',
  width: parseFloat(board.style.width) || null,
  height: parseFloat(board.style.height) || null,
}))
