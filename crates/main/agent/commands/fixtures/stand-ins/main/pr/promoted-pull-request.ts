// Links the pull request of a promoted item, as the recorded world says.
export const linkPromotedPullRequest = (_tasks: unknown, taskId: string, externalUrl: string, projectPath: string) => globalThis.recordedCalls.linkPromoted(taskId, externalUrl, projectPath);

// Other modules name these as they load, and no command that is recorded asks for one.
export const [promotedPullRequestFields] = [] as undefined[];
