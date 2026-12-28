// `p-queue` asks for this function as it loads, and the recorder refuses it. Without it, `p-queue` does what it
// does in a browser. Imported before everything else.
(process as { getBuiltinModule?: unknown }).getBuiltinModule = undefined;

export {};
