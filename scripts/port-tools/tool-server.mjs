/**
 * Asks a program's own tool server, as an agent's client does. Its address and its token are in the file each program
 * writes into a project it opens.
 */
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { sleep } from '../port-bench/cdp.mjs';

const fileOf = (project) => path.join(project, '.kangentic', 'mcp-config.json');

/** Before a start, so the file that is there afterwards is of this start. */
export function forgetToolServer(project) {
  fs.rmSync(fileOf(project), { force: true });
}

/** @returns {Promise<{ url: string, token: string }>} */
export async function findToolServer(project, timeoutMs = 30_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const { url, headers } = JSON.parse(fs.readFileSync(fileOf(project), 'utf8')).mcpServers.kangentic;
      return { url, token: headers['X-Kangentic-Token'] };
    } catch {
      // Not written yet, or half of it.
      await sleep(100);
    }
  }
  throw new Error(`no tool server was named in ${fileOf(project)}`);
}

/** One request as it is, and the whole answer. `fetch` would not send another `Host`. */
export function send(url, { method = 'POST', headers = {}, body, timeoutMs = 60_000 } = {}) {
  return new Promise((resolve, reject) => {
    const request = http.request(url, { method, headers }, (response) => {
      const pieces = [];
      response.on('data', (piece) => pieces.push(piece));
      response.on('end', () => {
        const text = Buffer.concat(pieces).toString('utf8');
        resolve({ status: response.statusCode, type: response.headers['content-type'] ?? null, allow: response.headers.allow ?? null, text });
      });
      response.on('error', reject);
    });
    request.setTimeout(timeoutMs, () => { request.destroy(new Error(`no answer within ${timeoutMs} ms`)); });
    request.on('error', reject);
    request.end(body);
  });
}

export const ACCEPTS = { 'content-type': 'application/json', accept: 'application/json, text/event-stream' };

/** `caller` is the last part of the address: the session of the agent that asks. */
export function openToolServer({ url, token }, caller) {
  const address = caller ? `${url}/${caller}` : url;
  let last = 0;
  async function ask(method, params) {
    last += 1;
    const body = JSON.stringify({ jsonrpc: '2.0', id: last, method, params });
    const answer = await send(address, { headers: { ...ACCEPTS, 'x-kangentic-token': token }, body });
    if (answer.status !== 200) return { status: answer.status, text: answer.text };
    const { result, error } = JSON.parse(answer.text);
    return result ?? { error };
  }
  return {
    ask,
    hello: () => ask('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'compare', version: '1' } }),
    list: () => ask('tools/list', {}),
    call: (name, input = {}) => ask('tools/call', { name, arguments: input }),
  };
}

/** The text of an answer of a tool. */
export const textOf = (answer) => (answer.content ?? []).map((part) => part.text ?? `[${part.type}]`).join('\n');
