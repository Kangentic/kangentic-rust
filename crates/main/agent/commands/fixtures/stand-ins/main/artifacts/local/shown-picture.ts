// The picture that an answer holds, as the world has it.
export async function shownPicture(image: { getSize: () => { width: number; height: number }; strip?: string[] }, fullPng: () => Promise<Buffer>, overLink: boolean) {
  if (image.strip) globalThis.recordedCalls.note('shown-strip', image.strip, overLink);
  else globalThis.recordedCalls.note('shown', (await fullPng()).toString(), overLink);
  const { shown } = globalThis.recordedWorld.picture ?? {};
  return shown === undefined ? { base64: 'cGljdHVyZQ==', mimeType: 'image/png', width: 100, height: 50 } : shown;
}
