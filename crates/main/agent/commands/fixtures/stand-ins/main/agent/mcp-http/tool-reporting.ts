// Notes what a command reports.
export const mcpCommandReporter = { report: (error: unknown, options: { tags: { command: string; stage: string }; level?: string }) => globalThis.recordedCalls.report(error, options) };

// Other modules name these as they load, and no command that is recorded asks for one.
export const [mcpToolReporter, mcpRequestReporter, mcpToolCallerOf, runReportedTool, withToolReporting] = [] as undefined[];
