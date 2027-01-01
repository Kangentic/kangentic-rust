import { KimiAdapter } from '../../../../../../../src/main/agent/adapters/kimi/kimi-adapter';
import { toStoredCliTarget, type CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import type { StoredCliTarget } from '../../../../../../../src/shared/types';
import { linux, on, ssh, windows, wsl } from '../../../copilot/fixtures/record/computer';

/** What lies in Kimi's own folder. Each setup has a file there but for the first three. */
const MODEL = '[models.mine]\nmodel = "x"\n';
const setups: Record<string, Record<string, string>> = {
  'no-home': {}, 'home-is-a-file': { '': 'not a folder' }, 'config-is-a-folder': { '/config.toml/x': '' },
  nothing: { '/other': '' }, credential: { '/credentials/kimi-code.json': '{}' }, 'another-file': { '/credentials/kimi.lock': '' }, 'login-of-a-server': { '/credentials/mcp/server.json': '{}' },
  'model-without-default': { '/config.toml': MODEL }, 'default-model': { '/config.toml': `default_model = "mine"\n${MODEL}` }, 'default-model-alone': { '/config.toml': 'default_model = "mine"\n' }, 'blank-default': { '/config.toml': 'default_model = "  "\n' }, 'blank-default-with-model': { '/config.toml': `default_model = "  "\n${MODEL}` },
  'empty-default': { '/config.toml': 'default_model = ""\n' }, 'broken-config': { '/config.toml': 'no toml [[' }, 'empty-config': { '/config.toml': '' }, 'credential-and-model': { '/credentials/a.json': '', '/config.toml': MODEL },
};
const at = (home: string, setup: string) => Object.fromEntries(Object.entries(setups[setup]).map(([path, text]) => [`${home}/.kimi-code${path}`, text]));

const ask = (_setup: string, cliPath: string | null, cliTarget: StoredCliTarget | null, model: string | null) => on(() => {
  const check = new KimiAdapter().runtime.sessionId?.loginEvidence;
  if (!check) throw new Error('Kimi declares no login evidence');
  return check({ cliPath, cliTarget, accountHome: null });
}, { env: model === null ? {} : { KIMI_MODEL_NAME: model } })();
type Ask = Parameters<typeof ask>;
const stored = (place: CliPlace) => toStoredCliTarget(place) as StoredCliTarget;
const CLI = '/usr/bin/kimi';

export default {
  'kimi-login': {
    platform: linux, files: (setup: string) => ({ '/x': '', ...at('/home/dev', setup) }), call: ask,
    inputs: [
      ...Object.keys(setups).flatMap((setup): Ask[] => [[setup, CLI, null, null], [setup, CLI, null, ' example-model ']]),
      ['nothing', CLI, null, '  '], ['credential', null, null, null], ['credential', '', null, null],
    ] as Ask[],
  },
  // This computer is signed in, and so is the home that stands for the host. Only the distro's own home counts.
  'kimi-login-elsewhere': {
    platform: windows,
    files: (setup: string) => ({ ...at('C:/Users/dev', 'credential-and-model'), ...at('C:/hosts/host-1/home', 'credential'), ...at('//wsl.localhost/Ubuntu/home/dev', setup) }), call: ask,
    inputs: [
      ...Object.keys(setups).map((setup): Ask => [setup, CLI, stored(wsl()), 'example-model']), ['credential', CLI, stored(ssh), null], ['credential', CLI, { kind: 'wsl', distro: 'Ubuntu' }, null], ['credential', null, stored(wsl()), null],
    ] as Ask[],
  },
};
