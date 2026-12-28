// The picture QrImage shows, as rows of dark (#) and light (.) pixels. The original gets it from the `qrcode`
// package, which draws these pixels on a canvas.
import QRCode from 'qrcode';
import { getImageWidth, getOptions, qrToImageData } from 'qrcode/lib/renderer/utils';

export function qrPixels(value: string, size: number): string[] {
  const options = getOptions({ margin: 1, width: size });
  const code = QRCode.create(value, {});
  const width = getImageWidth(code.modules.size, options);
  const pixels = new Uint8ClampedArray(width * width * 4);
  qrToImageData(pixels, code, options);
  return Array.from({ length: width }, (_, row) => Array.from({ length: width }, (_column, column) => (pixels[(row * width + column) * 4] === 0 ? '#' : '.')).join(''));
}

export const qrInputs: [string, number][] = [
  ['hello', 21], ['hello', 50], ['12345678', 31], ['HTTPS://A.EXAMPLE/1', 64], ['https://example.com/pair?code=ABC123', 70],
  ['kangentic://pair?relay=wss%3A%2F%2Frelay.example&token=abcdefghijklmnopqrstuvwxyz0123456789', 90],
  ['A mix 1234567890123 OF KINDS and \u00fc \u4e2d\u6587', 80], ['x'.repeat(300), 100], ['0'.repeat(200), 60], ['ABC123'.repeat(20), 60],
  ['abc12345DEF678ghi', 60], ['a1b22c333d4444e55555f666666g7777777', 60], ['aAAbBBBBcCCCCCCCd', 60], ['A1B22C333D4444E55555F666666G7777777H88888888', 60],
  ['A'.repeat(40) + '1'.repeat(20) + 'b'.repeat(9) + 'C2'.repeat(12), 120], ['\u3042\u3001A\uff71\u212b', 60], ['1'.repeat(700) + 'abc' + 'X'.repeat(500), 300],
];
