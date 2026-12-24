JSON.stringify([...document.querySelectorAll('iframe')].map((frame) => {
    const box = frame.getBoundingClientRect();
    const shown = Math.max(0, Math.min(box.right, innerWidth) - Math.max(box.left, 0)) * Math.max(0, Math.min(box.bottom, innerHeight) - Math.max(box.top, 0));
    return { src: frame.src, x: box.left, y: box.top, zoom: frame.offsetWidth > 0 ? box.width / frame.offsetWidth : 1, shown };
  }))
