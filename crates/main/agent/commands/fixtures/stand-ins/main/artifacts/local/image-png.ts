// A PNG that says which picture it is of.
export async function imagePng(image: { getSize: () => { width: number; height: number } }, purpose: string) {
  const { width, height } = image.getSize();
  globalThis.recordedCalls.note('png', width, height, purpose);
  return Buffer.from(`${width}x${height}`);
}
export const resetBitmapOrder = undefined;
