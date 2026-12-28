/**
 * An agent's adapter looks for a file while it loads, on macOS and Linux, and the recorder refuses that outside a
 * case. Imported before the agents, this gives them an empty disk in memory to look at.
 */
const recorder = globalThis as { portRecordFiles?: { files: Map<string, Buffer>; folders: Set<string> } };

recorder.portRecordFiles = { files: new Map(), folders: new Set() };

/** Called once everything has loaded, so that a case with no files of its own is refused the disk again. */
export function takeAwayDisk(): void {
  recorder.portRecordFiles = undefined;
}
