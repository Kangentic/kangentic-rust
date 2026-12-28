// Everything that can be read from the original's session manager. A story notes what changed since its last look.
import type { SessionManager } from '../../../../../../src/main/pty/session-manager';

type Read = (manager: SessionManager, id: string) => unknown;

const PROJECT = 'project-1';

const OF_MANAGER: Record<string, Read> = {
  queued: (manager) => manager.queuedCount,
  slotsInUse: (manager) => manager.agentSlotsInUse,
  waitingForSlot: (manager) => manager.waitingForSlotCount,
  // JSON has no infinity.
  freeSlots: (manager) => String(manager.getFreeAgentSlots()),
  queue: (manager) => manager.listQueuedInputs().map((input) => [input.id, input.command]),
  claims: (manager) => [...manager.listColumnClaims(PROJECT)],
  holders: (manager) => manager.listColumnHolders(),
  counts: (manager) => manager.getSessionCounts(),
  focused: (manager) => [...manager.getFocusedSessions()],
  mounted: (manager) => [...manager.getMountedSessions()],
  sessions: (manager) => manager.listSessions(),
  localRunning: (manager) => manager.localRunningSessionIds(),
  summaries: (manager) => manager.listManagedSummaries(),
  usages: (manager) => manager.getUsageCache(),
  activities: (manager) => manager.getActivityCache(),
  reasons: (manager) => manager.getActivityReasonsCache(),
  events: (manager) => manager.getEventsCache(),
  firstOutputs: (manager) => manager.getFirstOutputCache(),
  usagesOfProject: (manager) => Object.keys(manager.getUsageCacheForProject(PROJECT)),
  activitiesOfProject: (manager) => Object.keys(manager.getActivityCacheForProject(PROJECT)),
  reasonsOfProject: (manager) => Object.keys(manager.getActivityReasonsCacheForProject(PROJECT)),
  eventsOfProject: (manager) => Object.keys(manager.getEventsCacheForProject(PROJECT)),
};

const OF_SESSION: Record<string, Read> = {
  session: (manager, id) => manager.getSession(id),
  hidden: (manager, id) => manager.isHiddenUntilAdopted(id),
  launching: (manager, id) => manager.isAgentLaunching(id),
  neverRan: (manager, id) => manager.agentNeverRan(id),
  shellDied: (manager, id) => manager.shellDiedBeforeLaunch(id),
  startPending: (manager, id) => manager.agentStartPending(id),
  taskOpen: (manager, id) => manager.isTaskOpen(id),
  writable: (manager, id) => manager.isWritable(id),
  homeAccount: (manager, id) => manager.getSessionHomeAccountId(id),
  draft: (manager, id) => manager.getPendingDraft(id),
  lastUserInput: (manager, id) => manager.getLastUserInputAt(id),
  dimensions: (manager, id) => manager.getDimensions(id),
  desktopDimensions: (manager, id) => manager.getLastDesktopDimensions(id),
  reportedTranscript: (manager, id) => manager.getAgentReportedTranscriptPath(id),
  reason: (manager, id) => manager.getActivityReason(id),
  turnAnchor: (manager, id) => manager.currentTurnAnchor(id),
  workStartedAt: (manager, id) => manager.workTurnStartedAt(id),
  reportsCommands: (manager, id) => manager.reportsBackgroundCommands(id),
  permissionOpen: (manager, id) => manager.permissionPromptOpen(id),
  keysBlocker: (manager, id) => manager.automatedKeysBlocker(id),
  openWork: (manager, id) => manager.getOpenWork(id),
  toolCalls: (manager, id) => manager.getToolCallCount(id),
  project: (manager, id) => manager.getSessionProjectId(id),
  task: (manager, id) => manager.getSessionTaskId(id),
  designFor: (manager, id) => manager.getDesignAgentFor(id),
  diedUnasked: (manager, id) => manager.agentDiedUnasked(id),
  terminalSlot: (manager, id) => manager.getCommandTerminalSlot(id),
  agentName: (manager, id) => manager.getSessionAgentName(id),
  endKeys: (manager, id) => manager.getPromptEndKeys(id),
  expectsTurn: (manager, id) => manager.expectsTurnAfterSubmit(id),
  pasteQueues: (manager, id) => manager.pasteQueuesMidTurn(id),
  pasteShown: (manager, id) => [10, 5_000].map((characters) => manager.pasteShownAs(id, characters)?.source ?? null),
  commandCwd: (manager, id) => manager.getSessionCommandCwd(id),
  cliTarget: (manager, id) => manager.getSessionCliTarget(id),
  pathContext: (manager, id) => manager.getSessionPathContext(id),
  pasteMode: (manager, id) => manager.bracketedPasteMode(id),
  permissionMode: (manager, id) => manager.getSessionPermissionMode(id),
  tearingDown: (manager, id) => manager.isSessionTeardownInFlight(id),
};

const OF_TASK: Record<string, Read> = {
  has: (manager, id) => manager.hasSessionForTask(id),
  live: (manager, id) => manager.findLiveSessionByTaskId(id)?.id,
  hasLive: (manager, id) => manager.hasLiveSessionForTask(id),
  liveOrStarting: (manager, id) => manager.hasLiveOrStartingSession(id),
  panes: (manager, id) => manager.listShellPanesOfTask(id).map((session) => session.id),
};

/** What reads differently than the last time, by name and id. */
export class Looks {
  private readonly seen = new Map<string, string>();

  changes(manager: SessionManager, sessionIds: string[], taskIds: string[]): Record<string, unknown> {
    const changed: Record<string, unknown> = {};
    const note = (key: string, value: unknown) => {
      const text = JSON.stringify(value ?? null);
      if (this.seen.get(key) === text) return;
      this.seen.set(key, text);
      changed[key] = JSON.parse(text);
    };
    for (const [name, read] of Object.entries(OF_MANAGER)) note(name, read(manager, ''));
    for (const id of sessionIds) for (const [name, read] of Object.entries(OF_SESSION)) note(`${id} ${name}`, read(manager, id));
    for (const id of taskIds) for (const [name, read] of Object.entries(OF_TASK)) note(`${id} ${name}`, read(manager, id));
    return changed;
  }
}
