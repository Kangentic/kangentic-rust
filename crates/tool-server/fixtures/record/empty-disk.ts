/**
 * An agent's adapter looks for a file while it loads, and the recorder refuses that outside a case. Imported
 * before the originals, this gives them an empty disk in memory to look at.
 *
 * It also makes Electron's `original-fs` fail to load, as under plain Node, where `src/main/git/original-fs.ts`
 * falls back to `node:fs`. The recorder has a disk in memory for that one only.
 */
const recorder = globalThis as { portRecordFiles?: { files: Map<string, Buffer>; folders: Set<string> }; Proxy: ProxyConstructor };

recorder.portRecordFiles = { files: new Map(), folders: new Set() };

const NodeProxy = globalThis.Proxy;
recorder.Proxy = new NodeProxy(NodeProxy, {
  construct: (target, given: [object, ProxyHandler<object>]) => {
    if (new Error().stack!.includes('original-fs')) throw new Error("Cannot find module 'original-fs'");
    return new target(...given);
  },
});

/** Called once everything has loaded, so that a case with no files of its own is refused the disk again. */
export function takeAwayDisk(): void {
  recorder.portRecordFiles = undefined;
  recorder.Proxy = NodeProxy;
}