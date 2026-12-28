// The branches of the recorded world.
export class WorktreeManager {
  constructor(private readonly projectPath: string) {}
  findWorktreeHoldingBranch(branch: string) { return globalThis.recordedCalls.branchHolder(this.projectPath, branch); }
}

// Other modules name these as they load, and no command that is recorded asks for one.
export const [writeWorktreeBaseBranch, stayedForBucket, removalSyscallOf, removalPathClassOf, holderTreeOf, worktreeSkipBeforeBase, assertRemovableWorktreePath, GitQueuePriority, GIT_QUEUE_CLEARED_MESSAGE, parseWorktreeBranches, prepareWorktreeForRemoval, prepareStaleWorktreeForCreation, setWorktreeRemovedListener, setWorktreeRemovingListener] = [] as undefined[];
