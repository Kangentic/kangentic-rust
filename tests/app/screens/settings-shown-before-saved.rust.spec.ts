import { test, expect } from '@playwright/test';
import type { Browser, Page } from '@playwright/test';
import { launchPage, createProject } from './helpers';

/**
 * A changed setting shows at once here, and is written to the file afterwards. 0.74.0 shows it when the file is written
 * and read again, so three cases of `settings-panel.spec.ts` and `theme-swatch-grid.spec.ts` wait for a state that never
 * comes. These are the same three with the order of this app: what the user typed or picked stays while writes land
 * behind it.
 */

let browser: Browser;
let page: Page;

test.beforeAll(async () => {
  const result = await launchPage();
  browser = result.browser;
  page = result.page;
  await createProject(page, `Settings Ahead ${Date.now()}`);
});

test.afterAll(async () => {
  await browser?.close();
});

interface HeldWrite {
  fontSize: number;
  released: boolean;
  release: () => Promise<void>;
}

interface HoldingWindow {
  __heldFontSizeSets: HeldWrite[];
  __restoreConfigSet: () => void;
}

async function openTab(name: string) {
  await page.getByTestId('settings-button').click();
  await page.locator('h2:has-text("Settings")').waitFor({ state: 'visible', timeout: 3000 });
  await page.getByRole('button', { name, exact: true }).click();
}

async function closeSettings() {
  await page.keyboard.press('Escape');
  await page.locator('h2:has-text("Settings")').waitFor({ state: 'hidden', timeout: 2000 });
}

test.describe('Terminal font size', () => {
  const field = () => page.locator('[data-testid="setting-row-terminal.fontSize"] input');

  /** Every write of the font size waits until the test lets it through. */
  async function holdWrites() {
    await page.evaluate(() => {
      const configApi = window.electronAPI.config as unknown as { set: (partial: unknown) => Promise<unknown> };
      const originalSet = configApi.set;
      const holder = window as unknown as HoldingWindow;
      holder.__heldFontSizeSets = [];
      holder.__restoreConfigSet = () => { configApi.set = originalSet; };
      configApi.set = (partial: unknown) => {
        const fontSize = (partial as { terminal?: { fontSize?: unknown } } | null)?.terminal?.fontSize;
        if (typeof fontSize !== 'number') return originalSet(partial);
        return new Promise((resolve, reject) => {
          const held: HeldWrite = {
            fontSize,
            released: false,
            release: () => {
              held.released = true;
              return originalSet(partial).then(resolve, reject);
            },
          };
          holder.__heldFontSizeSets.push(held);
        });
      };
    });
  }

  const readHeld = () => page.evaluate(() =>
    (window as unknown as HoldingWindow).__heldFontSizeSets.map((held) => held.fontSize));

  const release = (index: number) => page.evaluate((heldIndex) =>
    (window as unknown as HoldingWindow).__heldFontSizeSets[heldIndex].release(), index);

  /** Lands what is still held, and takes the hold away. */
  const releaseAll = () => page.evaluate(async () => {
    const holder = window as unknown as HoldingWindow;
    for (const held of holder.__heldFontSizeSets) {
      if (!held.released) await held.release();
    }
    holder.__restoreConfigSet();
  });

  /** What the page holds, which is what the field and the terminals read. */
  const readShown = () => page.evaluate(() => (window as unknown as {
    __zustandStores: { config: { getState: () => { globalConfig: { terminal: { fontSize: number } } } } };
  }).__zustandStores.config.getState().globalConfig.terminal.fontSize);

  const readSaved = () => page.evaluate(async () =>
    ((await window.electronAPI.config.getGlobal()) as { terminal: { fontSize: number } }).terminal.fontSize);

  /** Two frames, so that a change of the store is drawn before the field is read. */
  const waitForDrawing = () => page.evaluate(() => new Promise<void>((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
  }));

  /** Types 10 and then 16, and leaves both writes held. */
  async function typeTwoSizes() {
    await expect(field()).toHaveValue('14');
    await field().click();
    await field().press('ControlOrMeta+a');
    await field().pressSequentially('10');
    await expect.poll(readHeld).toEqual([10]);
    await expect.poll(readShown).toBe(10);
    await field().press('Backspace');
    await expect(field()).toHaveValue('1');
    await field().pressSequentially('6');
    await expect(field()).toHaveValue('16');
    await expect.poll(readHeld).toEqual([10, 16]);
  }

  test.beforeEach(async () => {
    await openTab('Terminal');
    await holdWrites();
  });

  test.afterEach(async () => {
    await releaseAll();
    await field().fill('14');
    await field().blur();
    await expect.poll(readSaved, { timeout: 3000 }).toBe(14);
    await closeSettings();
  });

  test('the last size typed shows at once, and an earlier write that lands does not bring its own back', async () => {
    await typeTwoSizes();
    await expect.poll(readShown).toBe(16);
    expect(await readSaved()).toBe(14);

    await release(0);
    await expect.poll(readSaved, { timeout: 3000 }).toBe(10);
    await waitForDrawing();
    expect(await readShown()).toBe(16);
    await expect(field()).toHaveValue('16');
    await expect(field()).toBeFocused();

    await release(1);
    await expect.poll(readSaved, { timeout: 3000 }).toBe(16);
    await waitForDrawing();
    expect(await readShown()).toBe(16);
    await expect(field()).toHaveValue('16');
    await expect(field()).toHaveAttribute('aria-invalid', 'false');
  });

  test('a change from outside to a size typed earlier shows in the field', async () => {
    await typeTwoSizes();
    await release(0);
    await release(1);
    await expect.poll(readSaved, { timeout: 3000 }).toBe(16);
    await waitForDrawing();
    await expect(field()).toHaveValue('16');

    // Refused, so the field holds a draft when the change comes.
    await field().pressSequentially('0');
    await expect(field()).toHaveValue('160');
    await expect(field()).toHaveAttribute('aria-invalid', 'true');

    await releaseAll();
    await page.evaluate(async () => {
      const stores = (window as unknown as {
        __zustandStores: { config: { getState: () => { updateConfig: (partial: { terminal: { fontSize: number } }) => Promise<unknown> } } };
      }).__zustandStores;
      await stores.config.getState().updateConfig({ terminal: { fontSize: 10 } });
    });
    await expect.poll(readShown, { timeout: 3000 }).toBe(10);
    await expect(field()).toHaveValue('10');
    await expect(field()).toHaveAttribute('aria-invalid', 'false');
    await expect(field()).toBeFocused();
  });
});

test.describe('Theme', () => {
  const tile = (id: string) => page.getByTestId(`theme-tile-${id}`);
  const followSwitch = () => page.getByRole('switch', { name: 'Follow system appearance' });

  const appliedTheme = () => page.evaluate(() => {
    const themeClass = Array.from(document.documentElement.classList).find((name) => name.startsWith('theme-'));
    return themeClass ? themeClass.slice('theme-'.length) : 'dark';
  });

  const readSaved = () => page.evaluate(async () => {
    const saved = await window.electronAPI.config.getProjectOverrides();
    return { follows: saved?.themeFollowsSystem ?? null, dark: saved?.themeDark ?? null };
  });

  test('a tile picked before the follow switch is saved becomes the dark theme of the pair', async () => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await openTab('Theme');
    await page.getByTestId('theme-grid').waitFor({ state: 'visible', timeout: 3000 });
    await page.evaluate(() => {
      const configApi = window.electronAPI.config;
      const original = configApi.setProjectOverridesByPath.bind(configApi);
      let open: () => void = () => {};
      const gate = new Promise<void>((resolve) => { open = resolve; });
      (window as unknown as { __openGate: () => void }).__openGate = () => {
        configApi.setProjectOverridesByPath = original;
        open();
      };
      configApi.setProjectOverridesByPath = async (projectPath, overridesPatch) => {
        await gate;
        return original(projectPath, overridesPatch);
      };
    });
    const openGate = () => page.evaluate(() => (window as unknown as { __openGate: () => void }).__openGate());

    try {
      await followSwitch().click();
      await expect(followSwitch()).toHaveAttribute('aria-checked', 'true');
      await tile('moon').click();
      expect(await readSaved()).toEqual({ follows: false, dark: 'dark' });

      await openGate();
      await expect.poll(readSaved).toEqual({ follows: true, dark: 'moon' });
      await page.getByTestId('setting-row-theme').locator(':scope > div').first().hover();
      await expect.poll(appliedTheme).toBe('moon');
      await expect(tile('moon')).toHaveAttribute('aria-checked', 'true');
    } finally {
      await openGate();
      await page.emulateMedia({ colorScheme: null });
      await closeSettings();
    }
  });
});
