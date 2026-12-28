/**
 * How long a tool of an agent takes, from its call to the answer. No agent runs: the calls go to the address
 * both programs write into the project for a Claude started outside them.
 *
 * Such a call never touches the page, so the hold of `--hold` cannot prove it. A relay in front of the server
 * that keeps each request for the same time does.
 */
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { sleep } from '../port-bench/cdp.mjs';
import { median } from '../port-bench/numbers.mjs';

const WARM_UP_CALLS = 20;
const CALLS = 200;
const CALLERS = 20;
const CALLS_OF_EACH = 20;

/** The server of the program that has the project open. */
async function toolServer(project) {
  const file = path.join(project, '.kangentic', 'mcp-config.json');
  for (let tries = 0; tries < 100; tries += 1) {
    if (fs.existsSync(file)) {
      const { url, headers } = JSON.parse(fs.readFileSync(file, 'utf8')).mcpServers.kangentic;
      return { url: new URL(url), headers };
    }
    await sleep(100);
  }
  throw new Error('the program wrote no address of its tool server');
}

function call({ url, headers }, agent, name, toolArguments) {
  const body = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: toolArguments } });
  const startedAt = performance.now();
  return new Promise((resolve, reject) => {
    const request = http.request(url, {
      method: 'POST',
      agent,
      headers: { ...headers, 'Content-Type': 'application/json', Accept: 'application/json, text/event-stream', 'Content-Length': Buffer.byteLength(body) },
    }, (response) => {
      let text = '';
      response.setEncoding('utf8');
      response.on('data', (part) => { text += part; });
      response.on('end', () => {
        const milliseconds = performance.now() - startedAt;
        if (response.statusCode !== 200 || !text.includes('"result"') || text.includes('"isError":true')) {
          reject(new Error(`${name} answered ${response.statusCode}: ${text.slice(0, 200)}`));
        } else resolve(milliseconds);
      });
    });
    request.setNoDelay(true);
    request.once('error', reject);
    request.end(body);
  });
}

/** A relay that keeps each request for `holdMs` and then passes it on. */
async function relayTo(server, holdMs) {
  const relay = http.createServer((request, response) => {
    const parts = [];
    request.on('data', (part) => parts.push(part));
    request.on('end', () => setTimeout(() => {
      const onward = http.request(new URL(request.url, server.url), { method: request.method, headers: { ...request.headers, host: server.url.host } }, (answer) => {
        response.writeHead(answer.statusCode, answer.headers);
        answer.pipe(response);
      });
      onward.once('error', () => response.destroy());
      onward.end(Buffer.concat(parts));
    }, holdMs));
  });
  await new Promise((resolve) => { relay.listen(0, '127.0.0.1', resolve); });
  const url = new URL(server.url);
  url.port = String(relay.address().port);
  return { server: { ...server, url }, close: () => relay.close() };
}

/** Every caller asks each of these once, all callers at the same time. */
export async function callTools(project, tools) {
  const server = await toolServer(project);
  const agents = Array.from({ length: CALLERS }, () => new http.Agent({ keepAlive: true, maxSockets: 1 }));
  try {
    await Promise.all(agents.map(async (agent) => {
      for (const { name, arguments: toolArguments } of tools) await call(server, agent, name, toolArguments);
    }));
  } finally {
    for (const agent of agents) agent.destroy();
  }
}

/** The middle time of one tool, with one caller and with twenty at once. */
export async function timeTool(project, name, toolArguments, holdMs) {
  const direct = await toolServer(project);
  const relay = holdMs > 0 ? await relayTo(direct, holdMs) : null;
  const server = relay?.server ?? direct;
  // Each agent keeps one connection of its own.
  const agents = Array.from({ length: CALLERS }, () => new http.Agent({ keepAlive: true, maxSockets: 1 }));
  try {
    for (let index = 0; index < WARM_UP_CALLS; index += 1) await call(server, agents[0], name, toolArguments);
    const alone = [];
    for (let index = 0; index < (holdMs > 0 ? 20 : CALLS); index += 1) alone.push(await call(server, agents[0], name, toolArguments));
    const together = await Promise.all(agents.map(async (agent) => {
      const times = [];
      for (let index = 0; index < CALLS_OF_EACH; index += 1) times.push(await call(server, agent, name, toolArguments));
      return times;
    }));
    return { alone: median(alone), together: median(together.flat()) };
  } finally {
    for (const agent of agents) agent.destroy();
    relay?.close();
  }
}
