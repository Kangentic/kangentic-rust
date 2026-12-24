// The tools an agent inspects a preview with: their list, and what they make of an answer of the preview's server.
// The request itself goes through `node:http`, which the recorder refuses, so `tests/recordings/tools.rs` sends real ones.
import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { WebStandardStreamableHTTPServerTransport } from '@modelcontextprotocol/sdk/server/webStandardStreamableHttp.js';
// @ts-expect-error The recorder reads this as the text of the file.
import source from '../../../../src/devtools/mcp/preview-tools.ts?raw';
import * as previewTools from '../../../../src/devtools/mcp/preview-tools';
import { registerDevtoolsMcpTools } from '../../../../src/devtools/mcp/register';

/** The recorder exports what a module keeps to itself, too. */
const { formatBytes, screenshotToolResult, toolResult } = previewTools as unknown as {
  formatBytes: (bytes: number) => string;
  screenshotToolResult: (result: unknown, copy?: unknown) => unknown;
  toolResult: (result: unknown) => unknown;
};

/** The tools as an agent reads them. */
async function listTools(): Promise<unknown> {
  const server = new McpServer({ name: 'kangentic', version: '1' });
  registerDevtoolsMcpTools(server, {} as never, () => null);
  const transport = new WebStandardStreamableHTTPServerTransport({ sessionIdGenerator: undefined, enableJsonResponse: true });
  await server.connect(transport);
  const headers = { 'content-type': 'application/json', accept: 'application/json, text/event-stream' };
  const parsedBody = { jsonrpc: '2.0', id: 1, method: 'tools/list' };
  const response = await transport.handleRequest(new Request('http://127.0.0.1:4000/mcp/project', { method: 'POST', headers }), { parsedBody });
  const { result } = await response.json() as { result: { tools: unknown } };
  await server.close();
  return result.tools;
}

/** What each tool asks for, as its source has it: a request goes through `node:http`, which refuses the recorder. */
function requests(): unknown[] {
  const tools = (source as string).split('server.registerTool(').slice(1);
  return tools.filter((tool) => tool.includes('await callBridge({')).map((tool) => {
    const call = tool.slice(tool.indexOf('await callBridge({'));
    const members = call.slice(0, call.search(/\n\s*\}\),|\}\)\)/)).replace(/\s+/g, ' ');
    const sent = /(query|body): (?:(\w+) \? )?\{([^}]*)\}/.exec(members);
    return {
      name: /'(kangentic_devtools_\w+)'/.exec(tool)?.[1],
      method: /method: '(\w+)'/.exec(members)?.[1],
      path: /path: '([^']+)'/.exec(members)?.[1],
      onlyWith: sent?.[2] ?? null,
      sent: sent ? sent[3].split(',').map((member) => member.trim()).filter(Boolean) : null,
      timeout: /timeoutMs: ([\w ?()+]*\w)/.exec(members)?.[1] ?? null,
    };
  });
}

const plain = (value: unknown): unknown => JSON.parse(JSON.stringify(value));
const timing = { resolveMs: 1.5, bridgeRoundTripMs: 20, parseMs: 0.25, totalMs: 21.75 };
const shot = {
  mode: 'inline', format: 'jpeg', base64: 'cGljdHVyZQ==', byteLength: 7, width: 1200, height: 800, viewportWidth: 1200,
  viewportHeight: 800, metricsAvailable: true, deviceScaleFactor: 1.25, pixelsPerCssPixel: 1, scale: 1, fullPage: false, elementClip: null, retries: 0,
};
const inFile = {
  ...shot, mode: 'file', format: 'png', base64: undefined, byteLength: 4_000_000, filePath: 'C:\\repo\\.kangentic\\devtools-shots\\shot-é.png',
  fileUri: 'file:///C:/repo/.kangentic/devtools-shots/shot-%C3%A9.png', reason: 'over-max-bytes',
};
const copy = { filePath: '/work/captures/copies/screenshot-1.jpg', fileUri: 'file:///work/captures/copies/screenshot-1.jpg', location: 'local' };

export default {
  'preview-tools-list': { call: listTools, inputs: [[]] as [][] },
  'preview-tool-requests': { call: requests, inputs: [[]] as [][] },
  'preview-tool-result': {
    call: (result: unknown) => plain(toolResult(result)),
    inputs: [
      { ok: true, data: { activity: 'idle', count: 2 } },
      { ok: true, data: { _timing: 'its own', 10: 'b', 9: 'a' } },
      { ok: true, data: [{ ts: 1 }, 'zwölf 🎉'] },
      { ok: true, data: [] },
      { ok: true, data: null },
      { ok: true, data: 'plain text' },
      { ok: true, data: '' },
      { ok: true, data: 12.5 },
      { ok: true, data: false },
      { ok: false, error: { kind: 'no-instance', detail: 'No responding preview.' } },
      { ok: false, error: { kind: 'timeout', detail: 'No response within 5000ms.' } },
    ].map((result) => [{ ...result, _timing: timing }]),
  },
  'preview-screenshot-result': {
    call: (result: unknown, inlineCopy: unknown) => plain(screenshotToolResult(result, inlineCopy)),
    inputs: [
      [{ ok: true, data: shot }, null],
      [{ ok: true, data: shot }, copy],
      [{ ok: true, data: { ...shot, format: 'png', elementClip: { selector: '#task', box: { x: 1.5, y: 2, width: 3, height: 4 } } } }, null],
      [{ ok: true, data: { ...shot, base64: undefined } }, null],
      [{ ok: true, data: inFile }, null],
      [{ ok: true, data: { ...inFile, reason: undefined, format: 'jpeg', byteLength: 900 } }, null],
      [{ ok: true, data: { ...inFile, filePath: '/repo/.kangentic/devtools-shots/', byteLength: 2048 } }, null],
      [{ ok: true, data: { ...inFile, filePath: undefined, fileUri: undefined } }, null],
      [{ ok: false, error: { kind: 'http-500', detail: 'no window' } }, copy],
    ].map(([result, inlineCopy]) => [{ ...(result as object), _timing: timing }, inlineCopy]),
  },
  'preview-file-sizes': { call: formatBytes, inputs: [0, 1, 1023, 1024, 1075, 1126, 1_048_575, 1_048_576, 3_670_016, 123_456_789].map((bytes) => [bytes]) },
};
