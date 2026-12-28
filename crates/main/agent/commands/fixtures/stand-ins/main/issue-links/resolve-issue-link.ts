// The issues of the recorded world. `kangentic-agent-launch` has the original's lookup.
export const resolveIssueLink = (text: string, projectPath: string, _dependencies: unknown, task: { ownPullRequestUrl?: string | null }) => globalThis.recordedCalls.resolveIssue(text, projectPath, task.ownPullRequestUrl ?? null);

// Other modules name these as they load, and no command that is recorded asks for one.
export const [ISSUE_LINK_REFUSAL_MESSAGES, ISSUE_LINK_TITLE_MAX_LENGTH, canonicalIssueLinks, issueLinkRemovals, lookUpIssue] = [] as undefined[];
