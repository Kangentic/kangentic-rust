// What the core says of a session whose agent works. The seed and a test take this function into a script of their own.
(sessionId) => ({
  sessionId, activity: 'thinking', reason: { kind: 'turn-active' }, pendingToolCount: 0, subagentDepth: 0, backgroundShellIds: [],
  anonymousBackgroundShellCount: 0, exemptBackgroundShellIds: [], turnActive: true, permissionPending: false,
  permissionAwaitedToolId: null, permissionWaitKind: null, msSinceLastSignal: 1000, lastSignalAt: null, lastPtyOutputAt: null,
  msSincePtyOutput: null, pendingIdleArmed: false, needsUserSince: null, idleHintPending: false, retryFailurePending: false,
  recentTransitions: [], recentPtyChunks: [],
  compensationCounters: {
    staleThinking: 0, bgShellHatch: 0, stuckPendingTools: 0, forceThinking: 0, forceIdle: 0, unmatchedBgShellEnd: 0,
    ignoredInnerSubagentStop: 0, duplicateSubagentStop: 0, duplicateSubagentStart: 0, internalAgentToolEvent: 0, stuckSubagent: 0,
  },
})
