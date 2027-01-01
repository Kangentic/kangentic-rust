// Which moves end the agent of a task, and the reason a message for it is not sent.
import type { LiveSessionFate } from '../../../../../../src/main/ipc/helpers/live-session-fate';
import { exitAgentEndingReason, moveEndsAgent } from '../../../../../../src/main/ipc/helpers/move-ends-agent';
import type { Swimlane } from '../../../../../../src/shared/types';
import { lane } from '../../../../transition-engine/engine/fixtures/recordings/rows';

const FATE_KINDS: Array<LiveSessionFate | null> = [null, { kind: 'switch' }, { kind: 'handoff', targetAgent: 'codex' }, { kind: 'restart', reason: 'model' }, { kind: 'yield' }, { kind: 'keep' }];
const ENDINGS = [null, lane(), lane({ role: 'todo' }), lane({ role: 'done', auto_spawn: false }), lane({ auto_spawn: false }), lane({ role: 'todo', auto_spawn: false }), lane({ role: 'of tomorrow' as never })];

export default {
  'moves-that-end-agents': {
    call: (toLane: Swimlane | null, moved: LiveSessionFate | null) => {
      const ending = moveEndsAgent(toLane ?? undefined);
      return [ending, exitAgentEndingReason(ending, toLane ?? undefined, moved) ?? null];
    },
    inputs: ENDINGS.flatMap((toLane) => FATE_KINDS.map((moved) => [toLane, moved] as [Swimlane | null, LiveSessionFate | null])),
  },
};
