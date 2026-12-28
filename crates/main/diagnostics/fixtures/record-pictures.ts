// The arithmetic around a picture: its size, its pixels, and the rows of the PNG made from it.
import zlib from 'node:zlib';
import { bitmapPicture, encodePng, fittedSize, pngThatFits, scaleDown } from '../../../../src/main/artifacts/local/picture/picture-decode';

/** `pixels` is four bytes a pixel, in hex. */
export interface HexPicture {
  width: number;
  height: number;
  pixels: string;
}

const pictureOf = ({ width, height, pixels }: HexPicture) => ({ width, height, rgba: new Uint8Array(Buffer.from(pixels, 'hex')) });
const hexOf = (picture: ReturnType<typeof pictureOf>): HexPicture => ({
  width: picture.width,
  height: picture.height,
  pixels: Buffer.from(picture.rgba).toString('hex'),
});

function made(width: number, height: number, alpha: (pixel: number) => number = () => 255): HexPicture {
  const bytes: number[] = [];
  for (let pixel = 0; pixel < width * height; pixel += 1) {
    bytes.push((pixel * 37) % 256, (pixel * 91 + 13) % 256, (pixel * pixel * 5 + 200) % 256, alpha(pixel));
  }
  return { width, height, pixels: Buffer.from(bytes).toString('hex') };
}

/** What a PNG holds: the 13 bytes of its header, and its rows with their filter still on. */
function readPng(png: Buffer): { header: string; rows: string } {
  const read = { header: '', rows: '' };
  for (let offset = 8; offset < png.length; offset += 12 + png.readUInt32BE(offset)) {
    const type = png.toString('ascii', offset + 4, offset + 8);
    const body = png.subarray(offset + 8, offset + 8 + png.readUInt32BE(offset));
    if (type === 'IHDR') read.header = body.toString('hex');
    if (type === 'IDAT') read.rows = zlib.inflateSync(body).toString('hex');
  }
  return read;
}

const seeThrough = (pixel: number): number => [255, 128, 0, 1, 77][pixel % 5];

export default {
  'picture-fitted-size': {
    call: fittedSize,
    inputs: [[8000, 6000, 4096], [3000, 9000, 4096], [640, 480, 4096], [4096, 4096, 4096], [4097, 1, 4096], [100000, 3, 256], [1, 1, 1], [5, 3, 2], [333, 222, 100]],
  },
  'picture-scale-down': {
    call: (picture: HexPicture, width: number, height: number) => hexOf(scaleDown(pictureOf(picture), width, height)),
    inputs: [
      [made(4, 2), 2, 1], [made(7, 5), 3, 2], [made(7, 5, seeThrough), 4, 4], [made(5, 5), 5, 5], [made(5, 5), 9, 9],
      [made(6, 1, seeThrough), 1, 1], [made(4, 2), 6, 1], [made(3, 8), 2, 3],
    ],
  },
  'picture-bitmap': {
    call: ({ width, height, pixels }: HexPicture, order: 'rgba' | 'bgra') =>
      hexOf(bitmapPicture(new Uint8Array(Buffer.from(pixels, 'hex')), { width, height, order })),
    inputs: [
      [made(5, 3, seeThrough), 'bgra'], [made(5, 3, seeThrough), 'rgba'], [made(3, 2), 'bgra'],
      [{ ...made(3, 1), width: 2 }, 'rgba'],
    ],
  },
  'picture-png': {
    call: (picture: HexPicture) => readPng(encodePng(pictureOf(picture))),
    inputs: [[made(9, 6)], [made(9, 6, seeThrough)], [made(1, 1)], [made(1, 5, seeThrough)], [made(40, 3)]],
  },
  'picture-png-that-fits': {
    call: (picture: HexPicture, maxEdge: number, maxPngBytes: number) => {
      const { png, width, height } = pngThatFits(pictureOf(picture), { maxPixels: 64_000_000, maxEdge, maxPngBytes });
      return { width, height, ...readPng(png) };
    },
    inputs: [[made(12, 6), 4096, 10_000], [made(12, 6), 5, 10_000], [made(12, 6), 4096, 10]],
  },
};
