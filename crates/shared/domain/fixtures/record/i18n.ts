import * as locales from '../../../../../src/shared/i18n/locales';
import type { AppLocale } from '../../../../../src/shared/i18n/locales';
import { constant, each } from './helpers';

const tags = [
  '', ' ', '-', 'en', 'en-US', 'EN_us', 'zh', 'zh-CN', 'zh-TW', 'zh-HK', 'zh_MO', 'zh-SG', 'zh-Hant', 'zh-Hant-CN', 'zh-Hans-TW', 'zh-hans-hant', 'pt', 'pt-PT', 'pt-BR', 'de-AT', ' fr-CA ', 'nl', 'tr-TR', 'cs--CZ',
  '-de', 'İt', 'ja-JP-u-ca-japanese', '\uFEFFko', 'x-klingon', 'zh-CN-tw',
];
const shipped: AppLocale[] = ['en', 'de', 'zh-CN'];

export default {
  'locale-list': constant(
    locales.APP_LOCALES.map((locale) => [locale, locales.LOCALE_NATIVE_NAMES[locale], locales.localeDisplayCode(locale), locales.SHIPPED_LOCALES.includes(locale)]),
  ),
  'locale-constants': constant([locales.SOURCE_LOCALE, locales.LOCALE_ARGUMENT_PREFIX, locales.SHIPPED_LOCALES]),
  'is-app-locale': { call: locales.isAppLocale, inputs: each(['en', 'zh-CN', 'zh-cn', '', 'nl', 'pt', null, undefined, 1, ['en']]) },
  'read-locale-argument': {
    call: locales.readLocaleArgument,
    inputs: each([[], ['app.exe', '--kangentic-locale=de'], ['--kangentic-locale=nl', '--kangentic-locale=de'], ['--kangentic-locale='], ['--kangentic-locale', 'de'], ['x--kangentic-locale=de'], ['--kangentic-locale=zh-TW', '--kangentic-locale=de'], ['--kangentic-locale=DE']]),
  },
  'match-system-locale': {
    call: (languages: string[], candidates: AppLocale[]) => locales.matchSystemLocale(languages, candidates),
    inputs: [
      ...tags.map((tag): [string[], AppLocale[]] => [[tag], [...locales.APP_LOCALES]]),
      [[], shipped], [['fr', 'zh-TW', 'de-CH'], shipped], [['nl', 'fr'], shipped], [['de'], []],
    ],
  },
  'resolve-active-locale': {
    call: (language: unknown, list: AppLocale[]) => locales.resolveActiveLocale(language, list),
    inputs: [['de', shipped], ['fr', shipped], ['zh-CN', shipped], ['xx', shipped], [null, shipped], [undefined, shipped], ['', shipped], ['DE', shipped]],
  },
  'compute-language-suggestion': {
    call: locales.computeLanguageSuggestion,
    inputs: [
      { systemLanguages: ['de-DE'], displayLanguage: undefined, hasAnsweredLanguageSuggestion: false },
      { systemLanguages: ['de-DE'], displayLanguage: null, hasAnsweredLanguageSuggestion: undefined },
      { systemLanguages: ['de-DE'], displayLanguage: undefined, hasAnsweredLanguageSuggestion: true },
      { systemLanguages: ['de-DE'], displayLanguage: 'en', hasAnsweredLanguageSuggestion: false },
      { systemLanguages: ['de-DE'], displayLanguage: 'xx', hasAnsweredLanguageSuggestion: false },
      { systemLanguages: ['en-US', 'de-DE'], displayLanguage: undefined, hasAnsweredLanguageSuggestion: false },
      { systemLanguages: ['nl', 'de-DE'], displayLanguage: undefined, hasAnsweredLanguageSuggestion: false },
      { systemLanguages: ['fr', 'de-DE'], displayLanguage: undefined, hasAnsweredLanguageSuggestion: false, shippedLocales: shipped },
      { systemLanguages: ['fr', 'en'], displayLanguage: undefined, hasAnsweredLanguageSuggestion: false, shippedLocales: ['de'] as AppLocale[] },
      { systemLanguages: [], displayLanguage: undefined, hasAnsweredLanguageSuggestion: false },
    ].map((input): [locales.LanguageSuggestionInput] => [input]),
  },
};
