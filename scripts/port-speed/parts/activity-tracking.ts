// The original's half of the part `activity-tracking`: what comes in while 20 agents work. The engine that decides
// whether an agent works is measured in the part `app-messages-sessions`, so here one that does nothing stands in for it.
import { ActivityEngine } from '../../../src/main/activity-engine/engine';
import { SessionTelemetry } from '../../../src/main/activity-engine/session-telemetry';
import type { SessionEvent, SessionUsage } from '../../../src/shared/types';
import { caseFrom, read } from '../kit';

interface Session { id: string; held: SessionEvent[]; next: SessionEvent[]; usage: SessionUsage }
const sessions: Session[] = JSON.parse(read('sessions.json'));

const state = { activity: 'thinking', pendingToolStack: [], activeBackgroundShellIds: new Set(), exemptBackgroundShellIds: new Set(), idleHintPending: false, idleTimestamp: null };
Object.assign(ActivityEngine.prototype, {
  initSession: () => undefined,
  processEvent: () => undefined,
  isInternalAgentEvent: () => false,
  getState: () => state,
  getOrCreateState: () => state,
  markThinkingSignal: () => undefined,
});

const nothing = (): void => undefined;
const telemetry = new SessionTelemetry({
  onUsageChange: nothing, onActivityChange: nothing, onEvent: nothing, onIdleTimeout: nothing, onPlanExit: nothing, onPRCandidate: nothing,
  onAgentSessionId: nothing, agentSessionIdOf: () => null, requestSuspend: nothing, isSessionRunning: () => true,
} as unknown as ConstructorParameters<typeof SessionTelemetry>[0]);
for (const { id, held } of sessions) {
  telemetry.initSession(id);
  telemetry.ingestEvents(id, held);
}

// The events are new objects each time, as they are when they are read from the agent's log.
const nextOf = sessions.map(({ id, next }): [string, string] => [id, JSON.stringify(next)]);
const batches = () => nextOf.map(([id, next]): [string, SessionEvent[]] => [id, JSON.parse(next)]);
const singles = () => {
  const given = batches();
  return given[0][1].flatMap((_, index) => given.map(([id, events]): [string, SessionEvent[]] => [id, [events[index]]]));
};
const ingest = (given: [string, SessionEvent[]][]): void => { for (const [id, events] of given) telemetry.ingestEvents(id, events); };
const lastHeld = (): string => {
  const held = telemetry.getEventsForSession(sessions[3].id);
  return `${held.length} ${held[499].toolId}`;
};

const usageOf = sessions.map(({ id, usage }): [string, string] => [id, JSON.stringify(usage)]);
let outputTokens = 1200;
const reports = () => {
  outputTokens += 50;
  return usageOf.map(([id, text]): [string, SessionUsage] => {
    const usage: SessionUsage = JSON.parse(text);
    usage.contextWindow.totalOutputTokens = outputTokens;
    return [id, usage];
  });
};

export default (async (): Promise<void> => {
  await caseFrom('take 400 events of 20 agents, one at a time', singles, ingest, lastHeld);
  await caseFrom('take 400 events of 20 agents, 20 at a time', batches, ingest, lastHeld);
  await caseFrom('take a status report of each of 20 agents', reports, (given) => { for (const [id, usage] of given) telemetry.processStatusUpdate(id, usage); }, () => {
    const { contextWindow, model, rateLimits } = telemetry.getUsageCache()[sessions[3].id];
    return `${contextWindow.totalOutputTokens} ${model.id} ${rateLimits?.length}`;
  });
  telemetry.dispose();
})();
