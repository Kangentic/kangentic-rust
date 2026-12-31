/**
 * What the terminal of a sign-in shows and takes. The original's `settings-accounts.spec.ts` and
 * `settings-accounts-flows.spec.ts` read the rows of this terminal from elements, and the port draws them on a canvas.
 * So the rows are selected with the mouse and copied here, and the agent writes down what it gets.
 *
 * The container has no desktop, so nothing holds what the page copies. The spec reads it from the question to the core,
 * and lays the text to paste into the browser's own clipboard. So it plays the port alone:
 * `node scripts/port-box.mjs specs sign-in-terminal`.
 */
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { chmodSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTempProject,
  getTestDataDir,
  launchApp,
  mockAgentPath,
} from './helpers';

const SUITE = 'sign-in-terminal';

/** Signs in as the original's mock does, but only once it reads an exclamation mark. */
function agentThatWaits(read: string): string {
  return `#!/usr/bin/env node
const fs = require('node:fs');
const mock = ${JSON.stringify(mockAgentPath('claude'))};
if (process.argv[2] === 'auth' && process.argv[3] === 'login') {
  let isFirst = true;
  process.stdin.setRawMode(true);
  process.stdout.write('FIRST-LINE\\r\\nSECOND-LINE\\r\\n');
  process.stdin.on('data', (typed) => {
    fs.appendFileSync(${JSON.stringify(read)}, typed);
    if (isFirst) process.stdout.write('LIVE-LINE\\r\\n');
    isFirst = false;
    if (String(typed).includes('!')) require(mock);
  });
} else {
  require(mock);
}
`;
}

/** Keeps each question of the page to the core that has a row of the terminal in it. */
async function keepWhatIsCopied(page: Page): Promise<void> {
  await page.evaluate(() => {
    const kept: string[] = [];
    (window as unknown as { copiedRows: string[] }).copiedRows = kept;
    const send = WebSocket.prototype.send;
    WebSocket.prototype.send = function keep(this: WebSocket, data: Parameters<typeof send>[0]) {
      if (typeof data === 'string' && data.includes('-LINE')) kept.push(data);
      send.call(this, data);
    };
  });
}

/** Selects the upper rows of the terminal, copies them, and gives the rows that the page handed to the core. */
async function copyWhatIsShown(page: Page): Promise<string[]> {
  const box = await page.getByTestId('account-login-terminal').boundingBox();
  if (!box) throw new Error('The terminal has no place on the page');
  await page.evaluate(() => { (window as unknown as { copiedRows: string[] }).copiedRows.length = 0; });
  await page.mouse.move(box.x + 3, box.y + 8);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width - 40, box.y + 150, { steps: 8 });
  await page.mouse.up();
  await page.keyboard.press('Control+c');
  const asked = await page.evaluate(() => (window as unknown as { copiedRows: string[] }).copiedRows);
  return asked.join().match(/FIRST-LINE|SECOND-LINE|LIVE-LINE/g) ?? [];
}

test('a sign-in shows what its program printed, once and in order, and takes keys and a paste', async () => {
  test.skip(process.platform === 'win32', 'the agent of this file is started by its first line');
  const profile = getTestDataDir(SUITE);
  const home = path.join(profile, 'claude-home');
  mkdirSync(home, { recursive: true });
  writeFileSync(path.join(home, '.mock-auth.json'), JSON.stringify({ email: 'default@example.com' }));
  const readFile = path.join(profile, 'read.txt');
  writeFileSync(readFile, '');
  const agent = path.join(profile, 'claude.js');
  writeFileSync(agent, agentThatWaits(readFile));
  chmodSync(agent, 0o755);
  writeFileSync(path.join(profile, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: agent } },
    git: { worktreesEnabled: false },
  }));
  const board = createTempProject(SUITE);
  const read = () => readFileSync(readFile, 'utf8');
  let app: Awaited<ReturnType<typeof launchApp>>['app'] | undefined;

  try {
    const launched = await launchApp({ dataDir: profile, extraEnv: { CLAUDE_CONFIG_DIR: home } });
    app = launched.app;
    const { page } = launched;
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await createProject(page, path.basename(board), board);
    await page.getByTestId('settings-button').click();
    await page.getByTestId('settings-tab-list').getByRole('button', { name: 'Accounts', exact: true }).click();
    const names = page.getByTestId('settings-card-accounts-claude').getByTestId('account-name');
    await expect(names).toHaveText(['default@example.com']);
    await page.getByTestId('accounts-add-claude').click();
    const dialog = page.getByTestId('account-login-dialog');
    await expect(dialog.getByTestId('account-login-terminal')).toBeVisible();

    // The dialog opened for this sign-in, so its terminal has the keyboard with no click.
    await expect(async () => {
      await page.keyboard.type('a');
      expect(read()).toContain('a');
    }).toPass({ timeout: 15_000 });

    // Not before the project is made, which loads the page again.
    await keepWhatIsCopied(page);
    await expect(async () => {
      expect(await copyWhatIsShown(page)).toEqual(['FIRST-LINE', 'SECOND-LINE', 'LIVE-LINE']);
    }).toPass({ timeout: 15_000 });

    await page.evaluate(() => navigator.clipboard.writeText('a pasted code\nof two lines'));
    await page.keyboard.press('Control+v');
    // A terminal gives the end of a line as the Enter key does.
    await expect.poll(read).toContain('a pasted code\rof two lines');
    // Neither Ctrl+C with a selection nor Ctrl+V reaches the program as a control byte.
    expect(read()).not.toMatch(/[\u0003\u0016]/);

    await page.keyboard.type('!');
    await expect(dialog).toHaveCount(0);
    await expect(names).toHaveCount(2);
    await expect(names.first()).toHaveText('default@example.com');
    await expect(names.last()).toHaveText(/^dev-.+@example\.com$/);
  } finally {
    await closeApp(app);
    cleanupTempProject(SUITE);
    cleanupTestDataDir(SUITE);
  }
});
