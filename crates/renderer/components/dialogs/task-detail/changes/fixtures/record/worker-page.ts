// What the worker of the pixel comparison finds around it. Import it before the worker, which reads `self` as it loads.

/** A picture that is decoded already: four bytes for each of its pixels. */
export interface Bitmap { width: number; height: number; data: Uint8ClampedArray; close(): void }

class StandInCanvas {
  private readonly pixels: Uint8ClampedArray;
  constructor(readonly width: number, readonly height: number) { this.pixels = new Uint8ClampedArray(width * height * 4); }
  getContext() {
    return {
      drawImage: ({ width, height, data }: Bitmap) => {
        for (let row = 0; row < Math.min(height, this.height); row += 1) {
          this.pixels.set(data.subarray(row * width * 4, (row * width + Math.min(width, this.width)) * 4), row * this.width * 4);
        }
      },
      getImageData: () => ({ data: this.pixels.slice() }),
      putImageData: ({ data }: { data: Uint8ClampedArray }) => { this.pixels.set(data); },
    };
  }
  /** Its bytes as they are, where a browser would make a PNG of them. */
  async convertToBlob() { return { bytes: this.pixels }; }
}

class StandInReader {
  result = '';
  onload: (() => void) | null = null;
  readAsDataURL({ bytes }: { bytes: Uint8ClampedArray }) {
    this.result = `data:image/png;base64,${Buffer.from(bytes).toString('base64')}`;
    queueMicrotask(() => this.onload?.());
  }
}

class StandInImageData { constructor(readonly data: Uint8ClampedArray) {} }

/** Another recording has a reader of its own, so this is done again before each comparison. */
export const setPage = () => Object.assign(globalThis, { OffscreenCanvas: StandInCanvas, FileReader: StandInReader, ImageData: StandInImageData });
Object.assign(globalThis, { self: globalThis });
