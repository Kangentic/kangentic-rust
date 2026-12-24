export const terminalTraceFilePath = (configDir: string): string => `${configDir}/logs/terminal-trace.jsonl`;
export const createTerminalTracePersistListener = (filePath: string) => ({ file: filePath });
