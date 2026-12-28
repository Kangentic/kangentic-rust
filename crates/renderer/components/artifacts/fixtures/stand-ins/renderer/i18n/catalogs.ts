// The original loads its catalogs with `import.meta.glob`, which only Vite has. The recordings are in English, whose
// texts are in the code, so nothing here may be asked for.
const notHere = (name: string) => async (): Promise<never> => {
  throw new Error(`${name} needs the catalogs, which a recording does not have`);
};

export const activateLocale = notHere('activateLocale');
export const createLocaleI18n = notHere('createLocaleI18n');
export const loadLocaleMessages = notHere('loadLocaleMessages');
