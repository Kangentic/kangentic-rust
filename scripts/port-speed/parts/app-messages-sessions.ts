// The original's half of the part `app-messages-sessions`: the engine that decides from an agent's events what it is
// doing. Its owner hears everything and does nothing. No timer runs out here on either side.
import { ActivityEngine } from '../../../src/main/activity-engine/engine';
import type { SessionEvent } from '../../../src/shared/types';
import { caseFrom, read, speedCase } from '../kit';

const turns: { id: string; events: SessionEvent[] }[] = JSON.parse(read('turns.json'));
const nothing = (): void => undefined;
const engine = new ActivityEngine({
  onActivityChange: nothing, onReasonChange: nothing, onSyntheticEvent: nothing, onTurnEnded: nothing, onTurnEndedHeld: nothing, onTurnStarted: nothing,
});
for (const { id } of turns) engine.initSession(id);

const told = (): string => {
  const { reason, pendingToolCount, turnActive, recentTransitions } = engine.getStatsSnapshot(turns[3].id)!;
  return `${reason.kind} ${pendingToolCount} ${turnActive} ${recentTransitions.map((step) => `${step.from} ${step.to} ${step.reasonKind} ${step.trigger} ${step.counterDelta ?? ''}`).join('|')}`;
};
// New objects each time, as they are when they are read from the agent's log.
const texts = turns.map(({ id, events }): [string, string] => [id, JSON.stringify(events)]);

export default (async (): Promise<void> => {
  await caseFrom('decide what 20 agents do by 400 events', () => texts.map(([id, events]): [string, SessionEvent[]] => [id, JSON.parse(events)]), (given) => {
    for (let index = 0; index < given[0][1].length; index += 1) for (const [id, events] of given) engine.processEvent(id, events[index]);
  }, told);
  for (let round = 0; round < 5; round += 1) for (const { id, events } of turns) for (const event of events) engine.processEvent(id, event);
  await speedCase('take a snapshot of one agent', () => engine.getStatsSnapshot(turns[3].id), told);
  await speedCase('ask what one agent is doing, and why', () => [engine.getState(turns[3].id)?.activity, engine.getActivityReason(turns[3].id)], told);
  engine.dispose();
})();
