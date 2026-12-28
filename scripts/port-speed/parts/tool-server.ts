// The original's half of the part `tool-server`: an agent asks over HTTP, on 127.0.0.1 alone, and both sides build
// all their tools for each request. The app behind the tools is made up. The asking is in the numbers too, and it is
// a plain socket on both sides.
import '../../../crates/libraries/mcp-server/fixtures/no-builtin-modules';
import { EventEmitter } from 'node:events';
import net from 'node:net';
import { startMcpHttpServer, type McpSteeringContext } from '../../../src/main/agent/mcp-http-server';
import { RequestResolver } from '../../../src/main/agent/mcp-http/project-resolver';
import { read, speedCase } from '../kit';

const projects = JSON.parse(read('projects.json'));
const resolverOf = () => new RequestResolver({
  ipcContext: { projectRepo: { list: () => projects } }, defaultContext: { getProjectPath: () => projects[0].path }, defaultProjectId: projects[0].id, defaultProjectName: projects[0].name,
} as unknown as ConstructorParameters<typeof RequestResolver>[0]);
const browser = () => ({ enabled: true, allowInteraction: true, allowNavigation: true, allowEval: true, restrictNavigationToLocalhost: false });
const sessionManager = Object.assign(new EventEmitter(), {
  getSessionTaskId: () => undefined, getDesignAgentFor: () => undefined, getCommandTerminalSlot: () => undefined, getCommandTerminalName: () => undefined,
  getSessionCommandCwd: () => projects[0].path, reportsBackgroundCommands: () => true,
});
const steering = { sessionManager, terminalSubmit: {}, designAgent: { isSet: () => false } } as unknown as McpSteeringContext;

export default (async (): Promise<void> => {
  const server = await startMcpHttpServer(resolverOf, browser, { bindAddress: '127.0.0.1' }, () => steering);
  const { host, port } = { host: '127.0.0.1', port: Number(new URL(server.baseUrl).port) };
  const ask = (method: string, params: object): Promise<string> => new Promise((resolve, reject) => {
    const body = JSON.stringify({ jsonrpc: '2.0', id: 1, method, params });
    const parts: Buffer[] = [];
    const socket = net.connect(port, host, () => socket.write(`POST /mcp/${projects[0].id}/session-1 HTTP/1.1\r\nHost: ${host}:${port}\r\nX-Kangentic-Token: ${server.token}\r\nConnection: close\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: ${body.length}\r\n\r\n${body}`));
    socket.on('data', (part) => parts.push(part));
    socket.on('error', reject);
    socket.on('end', () => { socket.destroy(); resolve(Buffer.concat(parts).toString('utf8')); });
  });
  const resultOf = (answer: string) => JSON.parse(answer.slice(answer.indexOf('{', answer.indexOf('\r\n\r\n')), answer.lastIndexOf('}') + 1)).result;
  await speedCase('answer tools/list', () => ask('tools/list', {}), (answer) => { const { tools } = resultOf(answer); return `${tools.length} ${JSON.stringify(tools).length}`; });
  await speedCase('answer a call of kangentic_list_projects', () => ask('tools/call', { name: 'kangentic_list_projects', arguments: {} }), (answer) => JSON.stringify(resultOf(answer).content));
  server.close();
})();
