import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { APPROVAL_READ_INTERVAL_MS, APPROVAL_READ_WAIT_MS, conversationFactsOf } from '../../../../../../src/main/running-work-approval/owner-approval';

type Changes = { transient?: boolean; workflowId?: string; shellFor?: { kind: 'task'; taskId: string }; designAgentFor?: string };

const readers = ['parseTranscriptWindow', 'locateSessionHistoryFile', 'readQueuedUserMessages'];
const facts = (changes: Changes & { agentSessionId?: string | null } | null, declared: string[] | null) => {
  const { get } = agentRegistry;
  const adapter = declared && { sessionType: 'reader_agent', ...Object.fromEntries(declared.map((name) => [name, () => undefined])) };
  agentRegistry.get = () => (adapter ?? undefined) as never;
  try {
    return conversationFactsOf({
      getSession: () => (changes ? { id: 's1', projectId: 'home', taskId: 't', agentSessionId: 'c1', cwd: '/mock/project', ...changes } : undefined),
      getSessionAgentName: () => 'reader', getSessionCliTarget: () => null, getAgentReportedTranscriptPath: () => '/mock/transcript.jsonl',
    } as never, 's1');
  } finally {
    agentRegistry.get = get;
  }
};

export default {
  'approval-read-times': { call: () => [APPROVAL_READ_WAIT_MS, APPROVAL_READ_INTERVAL_MS], inputs: [[]] },
  'conversation-facts': {
    call: facts,
    inputs: [[{}, readers], [{ transient: true }, readers], [{ agentSessionId: null }, readers], [{ agentSessionId: '' }, readers], [null, readers], [{}, null], ...readers.map((name) => [{}, readers.filter((other) => other !== name)] as [Changes, string[]])],
  },
};
