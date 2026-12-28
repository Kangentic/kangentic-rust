// On macOS and Linux the agent registry looks for nvm's folders as it loads. Until loading-ends.ts it finds an
// empty disk in memory instead of the recorder's refusal.
Object.assign(globalThis, { portRecordFiles: { files: new Map(), folders: new Set() } });
