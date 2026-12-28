// The queue of the history reads asks Node for built-in modules while it loads, and does without where there are none.
// The recorder refuses to be asked. Here nobody can ask, so this has to load first.
Object.assign(process, { getBuiltinModule: undefined });

export {};
