// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
import '../record/no-builtin-modules';
import { takeAwayDisk } from '../record/empty-disk';
import artifacts from '../record/artifacts';
import { buildServerInstructions } from '../../../../../../src/main/agent/mcp-http/server-instructions';
import { browserPaneRegistry } from '../../../../../../src/main/browser/browser-pane-registry';
import type { DesignRole } from '../../../../../../src/main/artifacts/design-roles';
import { open, OTHER, OWN, type World } from '../record/world';
import { withoutBoards } from './without-boards';

takeAwayDisk();

// What the server tells an agent when it connects.

interface Panes { taskId: string; projectId: string | null; url: string | null; alive: boolean }
function instructions(world: World, browser: { owner?: string; panes?: Panes[] } | null, role: DesignRole, canStartWorkflows: boolean): string {
  browserPaneRegistry.list = () => (browser?.panes ?? []) as unknown as ReturnType<typeof browserPaneRegistry.list>;
  return withoutBoards(buildServerInstructions(open(world).resolver, { browserAutomationEnabled: browser !== null, designRole: role, browserOwner: browser?.owner, canStartWorkflows }));
}
const pane = (taskId: string, url: string | null, projectId: string | null = OWN, alive = true): Panes => ({ taskId, url, projectId, alive });
const many = (count: number, name: (index: number) => string): World => ({
  projects: Array.from({ length: count }, (_, index) => ({ id: index === 1 ? OWN : `id-${index}`, name: name(index) })),
});

export default {
  ...artifacts,
  'server-instructions': {
    call: instructions,
    inputs: [
      // The agent that plans one workflow.
      [{}, null, 'unset', false],
      [{}, null, 'unset', true], [{ projects: [] }, null, 'unset', true], [{ projects: [] }, { panes: [pane('t', 'http://a', 'x')] }, 'outside', true],
      [{}, {}, 'drawer', true], [{}, {}, 'task_agent', true],
      [{}, { owner: 't1', panes: [pane('t1', 'http://localhost:1'), pane('t2', null, OTHER), pane('t3', 'x', OWN, false)] }, 'unset', true],
      [{}, { panes: [pane('t1', null)] }, 'unset', true], [{}, { panes: [pane('t1', `http://a/${'b'.repeat(80)}`), pane('t2', '')] }, 'unset', true],
      [{}, { panes: Array.from({ length: 7 }, (_, index) => pane(`t${index}`, `http://a/${index}`)) }, 'unset', true],
      [{}, { panes: [pane('t1', `${'a'.repeat(76)}\u{1F600}${'b'.repeat(9)}`)] }, 'unset', true],
      [{}, { owner: 't1', panes: [pane('design-agent::t1', 'http://hidden'), pane('t1', 'http://shown')] }, 'unset', true],
      [{}, { owner: 'design-agent::t1', panes: [pane('design-agent::t1', 'http://hidden')] }, 'drawer', true],
      [{ projects: [{ id: OWN, name: 'Remote', path: 'C:\\shell\\r', remote: { hostId: 'h1', path: '/srv/r' } }] }, {}, 'unset', true],
      [many(20, (index) => `Project ${index}`), null, 'unset', true], [many(21, (index) => `Project ${index}`), null, 'unset', true], [many(25, (index) => `${index} ${'long name '.repeat(8)}`), {}, 'unset', true],
      [many(2, () => 'Bad]\r\nname'), null, 'unset', true], [{}, { panes: [pane('t1', `http://a/${'b'.repeat(71)}`)] }, 'unset', true],
      [{ projects: [{ id: OWN, name: 'Remote', path: 'C:\\shell\\r', remote: { hostId: 'h1', path: `/srv/${'r'.repeat(4000)}` } }, { id: OTHER, name: 'Website', path: '/repos/website' }] }, {}, 'unset', true],
    ],
  },
};
