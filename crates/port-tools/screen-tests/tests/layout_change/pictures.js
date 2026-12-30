async ({ images, region, width }) => {
  // Cuts each frame to the region, as a small gray picture in base64, and says how bright the marker of the hold is in it. Without a region
  // only the brightness is told.
  const box = document.querySelector('[data-testid="layout-change-hold-marker"]').getBoundingClientRect();
  const draw = (bitmap, from, toWidth, toHeight) => {
    // The browser made the frames smaller than the page.
    const scale = bitmap.width / window.innerWidth;
    const context = new OffscreenCanvas(toWidth, toHeight).getContext('2d');
    context.imageSmoothingQuality = 'high';
    context.drawImage(bitmap, from.x * scale, from.y * scale, from.width * scale, from.height * scale, 0, 0, toWidth, toHeight);
    return context.getImageData(0, 0, toWidth, toHeight).data;
  };
  const told = [];
  for (const image of images) {
    const bitmap = await createImageBitmap(await (await fetch(`data:image/jpeg;base64,${image}`)).blob());
    const marker = draw(bitmap, box, 4, 2);
    let brightness = 0;
    for (let index = 0; index < marker.length; index += 4) brightness += marker[index] / (marker.length / 4);
    let picture = '';
    if (region) {
      const pixels = draw(bitmap, region, width, Math.max(1, Math.round(region.height * (width / region.width))));
      for (let index = 0; index < pixels.length; index += 4) {
        picture += String.fromCharCode(Math.round(pixels[index] * 0.299 + pixels[index + 1] * 0.587 + pixels[index + 2] * 0.114));
      }
    }
    told.push({ brightness, picture: btoa(picture) });
  }
  return told;
}
