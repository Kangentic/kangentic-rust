const frames = Array.from(document.querySelectorAll('.frame'));
const fit = () => {
  for (const frame of frames) {
    const board = frame.firstElementChild;
    const scale = Math.min(1, frame.clientWidth / board.width);
    board.style.transform = scale < 1 ? 'scale(' + scale + ')' : '';
    frame.style.height = board.height * scale + 'px';
  }
};
addEventListener('resize', fit);
const heard = new Set();
addEventListener('message', (event) => {
  const height = event.data && event.data.kngBoardHeight;
  const board = frames.map((frame) => frame.firstElementChild).find((element) => element.contentWindow === event.source);
  if (!board || !Number.isFinite(height) || height < 1 || height > 30000) return;
  const first = !heard.has(board);
  heard.add(board);
  if (event.data.kngOwnChange !== true && !(first && height > board.height)) return;
  board.height = height;
  fit();
});
fit();
