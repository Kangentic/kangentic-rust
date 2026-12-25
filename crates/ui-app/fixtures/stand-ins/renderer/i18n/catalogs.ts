// In place of the catalogs, which only Vite can find. `ui-sidebar` has the original.
import { i18n } from '@lingui/core';

type Load = (locale: string) => Promise<void>;
let load: Load = async () => undefined;

/** Says what loading a catalog does in this scene. */
export function loadsWith(next: Load): void {
  load = next;
}

export async function activateLocale(locale: string): Promise<void> {
  await load(locale);
  i18n.loadAndActivate({ locale, messages: {} });
}
export const createLocaleI18n = (): never => { throw new Error('no scene asks for a second language'); };
export const loadLocaleMessages = createLocaleI18n;
