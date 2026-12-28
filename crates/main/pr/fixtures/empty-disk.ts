// Imported before the original. The agent registry looks for installed Node versions while it loads, and finds none
// on this disk. `record.ts` takes it away before the first case.
(globalThis as { portRecordFiles?: unknown }).portRecordFiles = { files: new Map(), folders: new Set() };

export {};
