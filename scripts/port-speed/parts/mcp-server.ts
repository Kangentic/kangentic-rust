// The original's half of the part `mcp-server`: what the library does with the 116 tools once they are there. A whole
// request, with the building of the tools, is in the part `tool-server`.
import '../../../crates/libraries/mcp-server/fixtures/no-builtin-modules';
import { safeParse } from '@modelcontextprotocol/sdk/server/zod-compat.js';
import { buildConfiguredMcpServer } from '../../../src/main/agent/mcp-http-server';
import { RequestResolver } from '../../../src/main/agent/mcp-http/project-resolver';
import { read, speedCase } from '../kit';

type Given = Parameters<typeof buildConfiguredMcpServer>;
const resolver = new RequestResolver({
  ipcContext: { projectRepo: { list: () => [] } }, defaultContext: {}, defaultProjectId: 'project', defaultProjectName: 'Project',
} as unknown as ConstructorParameters<typeof RequestResolver>[0]);
const browser = () => ({ enabled: true, allowInteraction: true, allowNavigation: true, allowEval: true, restrictNavigationToLocalhost: false });
const server = buildConfiguredMcpServer(
  resolver, { tryReserve: () => true, limit: () => 1 }, browser, { designRole: 'unset', engine: {} } as unknown as Given[3], { projectId: 'project' } as Given[4],
  undefined, {} as Given[6], {} as Given[7],
);
const parts = server as unknown as {
  _registeredTools: Record<string, { inputSchema: Parameters<typeof safeParse>[0] }>;
  server: { _requestHandlers: Map<string, (request: object, extra: object) => Promise<{ tools: unknown[] }>> };
};
const list = parts.server._requestHandlers.get('tools/list');
const { inputSchema } = parts._registeredTools.kangentic_create_task;
const calls: unknown[] = JSON.parse(read('calls.json'));

export default (async (): Promise<void> => {
  await speedCase('write the list of 116 tools', async () => JSON.stringify((await list?.({ method: 'tools/list', params: {} }, {}))?.tools), (text) => String(text.length));
  await speedCase('check the arguments of 100 new tasks', () => calls.map((call) => safeParse(inputSchema, call)), (checked) => String(JSON.stringify(checked.map((result) => (result.success ? result.data : null))).length));
})();
