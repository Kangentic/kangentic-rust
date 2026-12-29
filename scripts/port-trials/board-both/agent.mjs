/**
 * Calls the tools of the app's own server for board-both.mjs, as an agent of the project does. The arguments of a call can
 * be made from the answers before it, and a picture counts by its size and its colors.
 */
import fs from 'node:fs';
import path from 'node:path';
import { inflateSync } from 'node:zlib';

const CHANNELS = { 0: 1, 2: 3, 4: 2, 6: 4 };

/** The size of a PNG, and the mean color of each part of it, in steps that hide how a letter is smoothed. */
export function lookOf(png) {
  const width = png.readUInt32BE(16);
  const height = png.readUInt32BE(20);
  const channels = CHANNELS[png[25]];
  if (png[24] !== 8 || !channels || png[28] !== 0) return { width, height };
  const parts = [];
  for (let at = 8; at < png.length;) {
    const length = png.readUInt32BE(at);
    if (png.toString('latin1', at + 4, at + 8) === 'IDAT') parts.push(png.subarray(at + 8, at + 8 + length));
    at += length + 12;
  }
  const raw = inflateSync(Buffer.concat(parts));
  const line = width * channels;
  const pixels = Buffer.alloc(line * height);
  for (let y = 0; y < height; y += 1) {
    const filter = raw[y * (line + 1)];
    for (let x = 0; x < line; x += 1) {
      const left = x >= channels ? pixels[y * line + x - channels] : 0;
      const up = y > 0 ? pixels[(y - 1) * line + x] : 0;
      const corner = x >= channels && y > 0 ? pixels[(y - 1) * line + x - channels] : 0;
      let guess = [0, left, up, (left + up) >> 1][filter];
      if (filter === 4) {
        const [a, b, c] = [Math.abs(up - corner), Math.abs(left - corner), Math.abs(left + up - 2 * corner)];
        guess = a <= b && a <= c ? left : b <= c ? up : corner;
      }
      pixels[y * line + x] = (raw[y * (line + 1) + 1 + x] + guess) & 255;
    }
  }
  const COLUMNS = 4;
  const colors = [];
  for (let row = 0; row < COLUMNS; row += 1) {
    for (let column = 0; column < COLUMNS; column += 1) {
      const sum = [0, 0, 0];
      let count = 0;
      for (let y = Math.floor((row * height) / COLUMNS); y < Math.floor(((row + 1) * height) / COLUMNS); y += 1) {
        for (let x = Math.floor((column * width) / COLUMNS); x < Math.floor(((column + 1) * width) / COLUMNS); x += 1) {
          for (let part = 0; part < 3; part += 1) sum[part] += pixels[y * line + x * channels + (channels > 2 ? part : 0)];
          count += 1;
        }
      }
      colors.push(sum.map((one) => Math.round(one / Math.max(count, 1) / 8) * 8).join(','));
    }
  }
  return { width, height, colors };
}

const PICTURE = /[A-Za-z]:[\\/][^"\n]*?\.png/g;
/** Names of files that hold the time of the call. */
const stamped = (words) => words.replace(/\b\d{4}-\d\d-\d\dT[\d-]+Z-[0-9a-f]+\b|\b\d{13}-[a-z0-9]{4,}\b|\b\d{8}T?-?\d{6,9}Z?-[a-z0-9]{4,}\b/g, '<stamp>');

function comparable(answer) {
  if (!answer?.content) return answer;
  const pictures = [];
  const content = answer.content.map((part) => {
    if (part.type === 'image') return { type: 'image', mimeType: part.mimeType, ...(part.mimeType === 'image/png' && lookOf(Buffer.from(part.data, 'base64'))) };
    if (part.type !== 'text') return part;
    for (const [file] of part.text.matchAll(PICTURE)) {
      const at = file.replaceAll('\\\\', '\\');
      if (fs.existsSync(at)) pictures.push(lookOf(fs.readFileSync(at)));
    }
    return { ...part, text: stamped(part.text) };
  });
  return { ...answer, content, ...(pictures.length > 0 && { pictures }) };
}

export const textOf = (answer) => (answer?.content ?? []).map((part) => part.text ?? '').join('\n');

/**
 * Each call is `[name, tool, arguments]`. The arguments may be a function of what `kept` holds and of the run. A fourth
 * part keeps something of the answer for later calls: `(kept, text, answer) => {}`. `onTime` hears how long each took.
 */
export async function callTools(run, calls, { caller = '', kept = run.kept ??= {}, onTime = null } = {}) {
  const file = path.join(run.project, '.kangentic', 'mcp-config.json');
  const { url, headers } = JSON.parse(fs.readFileSync(file, 'utf8')).mcpServers.kangentic;
  const answers = {};
  let session = {};
  const send = async (body) => {
    const answer = await fetch(`${url}${caller}`, {
      method: 'POST', body: JSON.stringify({ jsonrpc: '2.0', ...body }),
      headers: { ...headers, ...session, 'Content-Type': 'application/json', Accept: 'application/json, text/event-stream' },
    });
    const id = answer.headers.get('mcp-session-id');
    if (id) session = { 'mcp-session-id': id };
    const text = await answer.text();
    const line = text.split('\n').find((one) => one.startsWith('data:'));
    return { status: answer.status, body: text ? JSON.parse(line ? line.slice(5) : text) : null };
  };
  await send({ id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'board-both', version: '1' } } });
  await send({ method: 'notifications/initialized' });
  let id = 1;
  for (const [name, tool, given, keep] of calls) {
    id += 1;
    const args = typeof given === 'function' ? given(kept, run) : given;
    const from = performance.now();
    const { status, body } = await send({ id, method: 'tools/call', params: { name: tool, arguments: args } });
    onTime?.(name, performance.now() - from);
    keep?.(kept, textOf(body?.result), body?.result);
    answers[name] = body?.result ? comparable(body.result) : [status, body?.error ?? body];
  }
  return answers;
}
