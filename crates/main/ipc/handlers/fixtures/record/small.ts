// The language of the app, what goes to a window, and the lock of a task.
import { readLanguageInfo, saveLanguageForRestart } from '../../../../../../src/main/i18n/language-handlers';
import { recordPush } from '../../../../../../src/main/diagnostics/ipc-recorder';
import { sendToRenderer } from '../../../../../../src/main/ipc/send-to-renderer';
import { _taskLockCountForTesting, withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import type { AppLocale } from '../../../../../../src/shared/i18n/locales';
import { DEFAULT_CONFIG } from '../../../../../../src/shared/types';
import { Fake, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  const restore = replace({
    recordPush: (channel: string, values: unknown[], options?: { dropped?: boolean }) => { log(['record-push', channel, values, options?.dropped ?? false]); },
  }, () => ({ recordPush }));
  const window = {
    isDestroyed: () => world.windowGone ?? false,
    webContents: { send: (channel: string, ...values: unknown[]) => { fake.ask('send', channel, ...values); } },
  };
  return {
    end: restore,
    send: (channel: string, ...values: unknown[]) => { sendToRenderer(window as never, channel, ...values); },
    // The work takes so long, and may fail.
    lock: (taskId: string, name: string, milliseconds: number, error?: string) => {
      const work = withTaskLock(taskId, async () => {
        log(['starts', name]);
        if (milliseconds > 0) await new Promise((resolve) => { setTimeout(resolve, milliseconds); });
        log(['ends', name]);
        if (error) throw new Error(error);
        return name;
      });
      log(['asked', name]);
      return work;
    },
    // Two in one go, before anything else has its turn.
    'lock-twice': (taskId: string, milliseconds: number) => {
      for (const name of ['one', 'two']) {
        void withTaskLock(taskId, async () => {
          log(['starts', name]);
          await new Promise((resolve) => { setTimeout(resolve, milliseconds); });
          log(['ends', name]);
        });
      }
      log(['asked']);
    },
    held: () => _taskLockCountForTesting(),
  };
}

const LOCKS: Array<[World, Call[]]> = [
  [{}, [['held'], ['lock', 't', 'a', 0], ['held'], ['lock', 't', 'b', 0, 'It broke'], ['lock', 't', 'c', 0], ['held']]],
  [{}, [
    ['lock', 't', 'a', 100], ['lock', 't', 'b', 50, 'It broke'], ['lock', 'u', 'c', 10], ['lock', 't', 'd', 20], ['held'],
    ['tick', 10], ['held'], ['tick', 90], ['held'], ['tick', 50], ['held'], ['lock', 't', 'e', 0], ['tick', 20], ['held'],
  ]],
  [{}, [['lock-twice', 't', 5], ['held'], ['tick', 5], ['tick', 5], ['held'], ['lock', 't', 'a', 5], ['lock-twice', 't', 5], ['tick', 5], ['tick', 5], ['held'], ['tick', 5], ['held']]],
];

const SENDS: Array<[World, Call[]]> = [
  [{}, [['send', 'task:x'], ['send', 'task:x', 1, 'é', null, { a: [true] }]]],
  [{ windowGone: true }, [['send', 'task:x', 'p']]],
  [{ answers: { send: { $throws: 'Object has been destroyed' } } }, [['send', 'task:x', 'p']]],
];

const config = (changes: object) => ({ ...DEFAULT_CONFIG, ...changes });
const languageInfo = (activeLocale: AppLocale, changes: object, systemLanguages: string[], shippedLocales?: AppLocale[]) =>
  readLanguageInfo({ activeLocale, config: config(changes), systemLanguages, shippedLocales });
const saveLanguage = (locale: unknown, isSaved: boolean, shippedLocales?: AppLocale[]) => {
  const saved: unknown[] = [];
  const store = { load: () => DEFAULT_CONFIG, save: (partial: object) => { saved.push(partial); return isSaved; } };
  try {
    return { answer: saveLanguageForRestart(store, locale, shippedLocales), saved };
  } catch (error) {
    return { threw: (error as Error).message, name: (error as Error).name, saved };
  }
};

export default {
  'task-locks': scenarios(app, LOCKS),
  'sent-to-windows': scenarios(app, SENDS),
  'language-info': {
    call: languageInfo,
    inputs: [
      ['en', {}, []], ['en', {}, ['en-US']], ['en', {}, ['de-AT', 'en']], ['en', {}, ['tlh', 'fr-CA']], ['de', { displayLanguage: 'de' }, ['fr']],
      ['en', { displayLanguage: 'tlh' }, ['fr']], ['en', { displayLanguage: null }, ['fr']], ['en', { hasAnsweredLanguageSuggestion: true }, ['fr']],
      ['en', {}, ['zh-Hant-HK']], ['en', {}, ['pt-PT']], ['en', {}, ['de'], ['en', 'fr']], ['en', {}, ['de', 'fr'], ['en', 'fr']], ['en', {}, ['fr'], []],
    ] as Array<Parameters<typeof languageInfo>>,
  },
  'language-saves': {
    call: saveLanguage,
    inputs: [
      ['de', true], ['zh-CN', true], ['en', false], ['tlh', true], ['DE', true], ['', true], [null, true], [undefined, true], [7, true], [{ a: 'é' }, true], [['de'], true], ['de', true, ['en', 'fr']],
    ] as Array<Parameters<typeof saveLanguage>>,
  },
};
