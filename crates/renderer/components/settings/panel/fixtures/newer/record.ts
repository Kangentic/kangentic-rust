// What the settings of the desktop app say in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import { MCP_TOOL_MANIFEST, mcpToolDocsUrl } from '../../../../../../../src/renderer/components/settings/mcp-tool-manifest';

/** One tool of the list, which is new since then or says something else. */
function tool(wanted: string): unknown[] {
  const found = MCP_TOOL_MANIFEST.find(({ name }) => name === wanted);
  if (!found) throw new Error(`no tool ${wanted}`);
  return [found.name, found.label, found.blurb, found.category, mcpToolDocsUrl(found.name)];
}

export default {
  'mcp-tool': { call: tool, inputs: [
    ['kangentic_move_task_to_project'], ['kangentic_delete_project'], ['kangentic_update_project'],
    ['kangentic_create_board'], ['kangentic_update_board'], ['kangentic_delete_board'],
    ['kangentic_create_group'], ['kangentic_update_group'], ['kangentic_delete_group'],
  ] },
};
