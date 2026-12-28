// Imported first. A queue library the app uses asks Node for `async_hooks` while it loads, which the
// recorder refuses. The library also runs in browsers, so with the function gone it does without.
(process as { getBuiltinModule?: unknown }).getBuiltinModule = undefined;
