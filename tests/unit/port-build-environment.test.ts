import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { withoutSecrets } from '../../scripts/lib/build-environment.mjs';

const SCRIPTS = path.resolve(__dirname, '..', '..', 'scripts');

describe('the environment of a build with dx', () => {
  it('has no variable that is a secret by its name', () => {
    const secrets = { SOME_API_KEY: '1', My_Token: '2', DB_PASSWORD: '3', CLIENT_SECRET: '4', FeedCredentials_Name: '5' };
    const others = { Path: 'a', CARGO_HOME: 'b', RUSTFLAGS: 'c', CARGO_PROFILE_WASM_CHECK_DEBUG_ASSERTIONS: 'true' };
    expect(withoutSecrets({ ...secrets, ...others })).toEqual(others);
  });

  it('goes to every dx that a script starts', () => {
    const starting = fs.readdirSync(SCRIPTS, { withFileTypes: true, recursive: true })
      .filter((entry) => entry.isFile() && /\.m?js$/.test(entry.name))
      .map((entry) => path.join(entry.parentPath, entry.name))
      .filter((file) => fs.readFileSync(file, 'utf8').includes('DX_TELEMETRY_ENABLED'));
    expect(starting.length).toBeGreaterThan(0);
    const whole = starting.filter((file) => !/\.\.\.withoutSecrets\(\), DX_TELEMETRY_ENABLED/.test(fs.readFileSync(file, 'utf8')));
    expect(whole).toEqual([]);
  });
});
