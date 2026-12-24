// The pull request lookups of the recorded world.
export const linkPRForTask = (taskId: string, options: Parameters<typeof globalThis.recordedCalls.linkPullRequest>[1]) => globalThis.recordedCalls.linkPullRequest(taskId, options);

// Other modules name these as they load, and no command that is recorded asks for one.
export const [lastPRCheckAt, prunePRCheckStamps, clearPRCheckStamps, cancelPendingVerdictRepolls, cancelVerdictRepollsForTask, prResolveOptionsFromGitConfig, prRepollInFlightFromGitConfig, recordPushedBranchForSession, linkPR, autoLinkPRForTask] = [] as undefined[];
