import { describe, expect, it } from 'vitest';
import { openLinuxWindow } from '../../scripts/port-bench/linux-window.mjs';

describe('the real window on Linux', () => {
  it('starts nothing outside of the containers of the port, because it ends programs', async () => {
    await expect(openLinuxWindow({ executable: process.execPath, env: {} })).rejects.toThrow('in the test container only');
  });
});
