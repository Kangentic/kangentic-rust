// p-queue asks for two Node modules this way when it loads, and the recorder refuses that. It asks only where
// the function exists, as in a browser it does not, so here it does not exist either. Imported first.
(process as { getBuiltinModule?: unknown }).getBuiltinModule = undefined;
