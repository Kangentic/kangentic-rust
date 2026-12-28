// Every language monaco-editor brings, caught while it registers them. Import this before monaco's own entry file.
import './monaco-page';
// @ts-expect-error monaco has no types for its own modules
import { editor, languages as api } from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.api.js';

// @ts-expect-error the same
import { ILanguageConfigurationService } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/languages/languageConfigurationRegistry.js';
// @ts-expect-error the same
import { StandaloneServices } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/standaloneServices.js';

interface TokensFactory { create(): Promise<unknown> }
interface LanguagesApi {
  registerTokensProviderFactory(id: string, factory: TokensFactory): unknown;
  onLanguageEncountered(id: string, run: () => Promise<void>): unknown;
}

// The checks of a language start a worker for each text they hear of, so they hear of none.
Object.assign(editor, { onDidCreateModel: () => ({ dispose() {} }), onDidChangeModelLanguage: () => ({ dispose() {} }), getModels: () => [] });

const languages = api as LanguagesApi;
const factories = new Map<string, TokensFactory>();
const starts = new Map<string, () => Promise<void>>();
const real = { ...languages };

languages.registerTokensProviderFactory = (id, factory) => {
  factories.set(id, factory);
  return real.registerTokensProviderFactory(id, factory);
};
languages.onLanguageEncountered = (id, run) => {
  starts.set(id, run);
  return real.onLanguageEncountered(id, run);
};

interface Settings { underlyingConfig: { brackets?: unknown; colorizedBracketPairs?: unknown; wordPattern?: unknown; folding?: unknown } }

/** All monaco has been told of a language. */
export const settingsOf = (id: string): Settings => StandaloneServices.get(ILanguageConfigurationService).getLanguageConfiguration(id);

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

/** What the viewer reads of a language's configuration. The one of JSON is there once a JSON file was opened. */
export async function configurationOf(id: string): Promise<unknown> {
  await starts.get(id)?.();
  const { brackets, colorizedBracketPairs, wordPattern, folding } = settingsOf(id).underlyingConfig;
  const { offSide, markers } = (folding ?? {}) as { offSide?: boolean; markers?: unknown };
  const pattern = wordPattern instanceof RegExp ? String(wordPattern) : undefined;
  return plain({ brackets, colorizedBracketPairs, wordPattern: pattern, offSide, markers });
}
