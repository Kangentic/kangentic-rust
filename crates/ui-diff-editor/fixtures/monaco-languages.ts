// Every language monaco-editor brings, caught while it registers them. Import this before monaco's own entry file.
import './monaco-page';
// @ts-expect-error monaco has no types for its own modules
import { languages as api } from '../../../node_modules/monaco-editor/esm/vs/editor/editor.api.js';

interface TokensFactory { create(): Promise<unknown> }
interface LanguagesApi {
  registerTokensProviderFactory(id: string, factory: TokensFactory): unknown;
  onLanguageEncountered(id: string, run: () => Promise<void>): unknown;
  setLanguageConfiguration(id: string, configuration: Record<string, unknown>): unknown;
}

const languages = api as LanguagesApi;
const factories = new Map<string, TokensFactory>();
const starts = new Map<string, () => Promise<void>>();
const configurations = new Map<string, Record<string, unknown>>();
const real = { ...languages };

languages.registerTokensProviderFactory = (id, factory) => {
  factories.set(id, factory);
  return real.registerTokensProviderFactory(id, factory);
};
languages.onLanguageEncountered = (id, run) => {
  starts.set(id, run);
  return real.onLanguageEncountered(id, run);
};
languages.setLanguageConfiguration = (id, configuration) => {
  configurations.set(id, configuration);
  return real.setLanguageConfiguration(id, configuration);
};

/** The languages with a grammar, in the order monaco registers them. */
export const grammarLanguages = (): string[] => [...factories.keys()];

/** A regular expression as its source, because monaco reads nothing else of one in a grammar. */
function plain(value: unknown): unknown {
  if (value instanceof RegExp) return value.source;
  if (Array.isArray(value)) return value.map(plain);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).filter(([, member]) => member !== undefined).map(([key, member]) => [key, plain(member)]));
}

/** The grammar of a language, before monaco compiles it, which writes into it. */
export async function grammarOf(id: string): Promise<unknown> {
  return plain(await factories.get(id)?.create());
}

/** What the viewer reads of a language's configuration. */
export async function configurationOf(id: string): Promise<unknown> {
  await starts.get(id)?.();
  const { brackets, colorizedBracketPairs, wordPattern, folding } = configurations.get(id) ?? {};
  const { offSide, markers } = (folding ?? {}) as { offSide?: boolean; markers?: unknown };
  const pattern = wordPattern instanceof RegExp ? String(wordPattern) : undefined;
  return plain({ brackets, colorizedBracketPairs, wordPattern: pattern, offSide, markers });
}
