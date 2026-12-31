/**
 * What an agent that runs asks about a real page, for the two programs that play it: `session-page-tools.spec.ts` in
 * the original, and `crates/app/drive/drive-agent-page.mjs` in the port's real window. One list, so the answers compare.
 */
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { StreamableHTTPClientTransport } from '@modelcontextprotocol/sdk/client/streamableHttp.js';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';

const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const HOME = `<!doctype html><html><head><title>Prices</title><link rel="stylesheet" href="/styles.css"></head><body>
<h1 id="home">Prices</h1><div class="card"><img src="/dot.png" alt="A dot"><p>Ten a month</p></div>
<script>document.body.dataset.ran = 'yes'</script></body></html>`;
/** @type {Record<string, [string, string | Buffer]>} */
const FILES = {
  '/': ['text/html', HOME],
  '/second': ['text/html', '<!doctype html><html><head><title>Second</title></head><body><h1 id="second">Second</h1></body></html>'],
  '/compose': ['text/html', '<!doctype html><html><body><h1>Compose</h1><button id="send" onclick="window.close()">Send</button></body></html>'],
  '/styles.css': ['text/css', '.card { color: rgb(1, 2, 3); background: url(/dot.png); }'],
  '/dot.png': ['image/png', Buffer.from(PIXEL, 'base64')],
};

/** @returns {Promise<{ origin: string, close: () => Promise<void> }>} */
export async function startSite() {
  const site = http.createServer((request, response) => {
    const found = FILES[(request.url ?? '/').split('?')[0]];
    response.writeHead(found ? 200 : 404, { 'content-type': found?.[0] ?? 'text/plain' });
    response.end(found?.[1] ?? 'none');
  });
  await new Promise((resolve) => { site.listen(0, '127.0.0.1', () => resolve(undefined)); });
  const { port } = /** @type {import('node:net').AddressInfo} */ (site.address());
  return {
    origin: `http://127.0.0.1:${port}`,
    close: () => new Promise((resolve) => { site.close(() => resolve()); site.closeAllConnections(); }),
  };
}

/**
 * Connects as the agent of a session, through the file the program wrote for it.
 * @param {string} board
 * @param {string} sessionId
 */
export async function connectAsAgent(board, sessionId) {
  const configPath = path.join(board, '.kangentic', 'mcp-config.json');
  const { url, headers } = JSON.parse(fs.readFileSync(configPath, 'utf8')).mcpServers.kangentic;
  const client = new Client({ name: 'e2e-page-tools', version: '1.0.0' });
  await client.connect(new StreamableHTTPClientTransport(new URL(`${url}/${sessionId}`), { requestInit: { headers } }));
  return client;
}

/**
 * Every file below `folder` with its size, sorted.
 * @param {string} folder
 */
function filesOf(folder) {
  if (!fs.existsSync(folder)) return [];
  return fs.readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => path.join(entry.parentPath, entry.name))
    .map((file) => `${path.relative(folder, file)} ${fs.statSync(file).size}`)
    .sort();
}

/**
 * Plays all of it, and puts each answer into `kept`, so they are there also when a step fails.
 * @param {{
 *   client: Client, origin: string, board: string, pictures: string,
 *   kept: Array<{ tool: string, given: Record<string, unknown>, isError: boolean, text: string }>,
 * }} parts
 */
export async function askAboutPages({ client, origin, board, pictures, kept }) {
  /** @param {string} tool @param {Record<string, unknown>} [given] */
  const call = async (tool, given = {}) => {
    const result = await client.callTool({ name: `kangentic_${tool}`, arguments: given });
    const content = /** @type {Array<{ type: string, text?: string }>} */ (result.content ?? []);
    const answer = { tool, given, isError: result.isError === true, text: content.map((part) => part.text ?? `<${part.type}>`).join('\n') };
    kept.push(answer);
    return answer;
  };
  /** @param {string} tool @param {Record<string, unknown>} [given] */
  const works = async (tool, given = {}) => {
    const answer = await call(tool, given);
    assert.equal(answer.isError, false, `${tool}: ${answer.text}`);
    return answer.text;
  };
  const why = { purpose: 'for-user', reason: 'reading the prices' };

  await call('browser_open_pane', { ...why, url: 'javascript:alert(1)' });
  await call('browser_open_pane', { ...why, url: 'file:///etc/passwd' });
  await works('browser_open_pane', { ...why, url: `${origin}/` });
  assert.match(await works('browser_query_dom', { selector: '#home' }), /Prices/);
  await works('browser_list_panes');
  await call('browser_dock');

  await works('artifact_original', { name: 'Pricing page' });
  await works('artifact_kit', { fragments: { 'price-card': '.card', nothing: '.is-not-there' } });
  await works('artifact_list');

  assert.match(await works('browser_pop_out', { width: 700, height: 500, position: 'top-left' }), /display/);
  assert.match(await works('browser_query_dom', { selector: '#home' }), /Prices/);
  await works('browser_list_panes');
  await call('browser_pop_out', { width: 800, height: 600 });
  await works('browser_dock');
  assert.match(await works('browser_query_dom', { selector: '#home' }), /Prices/);

  await works('browser_open_pane', { ...why, url: `${origin}/second` });
  assert.match(await works('browser_query_dom', { selector: '#second' }), /Second/);
  await works('browser_close_pane');
  await call('browser_query_dom', { selector: 'body' });
  await works('browser_open_pane', { purpose: 'own-work', reason: 'measuring the page', url: `${origin}/` });
  await works('browser_close_pane');

  // A page that closes itself takes its pane along, and the next one opens. What the click itself answers is chance.
  await works('browser_open_pane', { ...why, url: `${origin}/compose` });
  await call('browser_click', { selector: '#send' });
  kept.pop();
  const deadline = Date.now() + 10_000;
  for (;;) {
    const { text } = await call('browser_list_panes');
    if (JSON.parse(text).panes.length === 0) break;
    kept.pop();
    assert.ok(Date.now() < deadline, `the pane is still there: ${text}`);
    await new Promise((resolve) => { setTimeout(resolve, 100); });
  }
  await call('browser_query_dom', { selector: 'body' });
  await works('browser_open_pane', { ...why, url: `${origin}/` });
  assert.match(await works('browser_query_dom', { selector: '#home' }), /Prices/);
  await works('browser_close_pane');

  const picture = path.join(pictures, 'dot.png');
  fs.writeFileSync(picture, Buffer.from(PIXEL, 'base64'));
  const saved = await works('artifact_save', { path: picture, name: 'A dot' });
  const artifactId = /artifact ([A-Za-z0-9_-]+)\)/.exec(saved)?.[1];
  assert.ok(artifactId, saved);
  await call('artifact_notes', { artifactId, notes: 'Make it larger' });
  await call('send_session_message', { agent: 'design', message: 'Draw a larger dot' });
  await call('artifact_notes', { artifactId, notes: 'And blue', version: 1 });
  await call('artifact_list');
  kept.push({ tool: 'the files', given: {}, isError: false, text: filesOf(path.join(board, '.kangentic', 'drawings')).join('\n') });
}
