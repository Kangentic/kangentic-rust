/**
 * The switch of the phone link in the running app, with a stand-in relay on 127.0.0.1 that counts who calls it. When
 * it goes, the computer can talk to a relay the owner did not turn on, or a pairing code stays open after it was
 * cancelled or the link was switched off.
 *
 * No phone takes part. What a paired phone does is tested in Rust, below `crates/main/mobile-bridge`.
 *
 * `node scripts/port-box.mjs specs phone-link` plays it.
 */
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import { existsSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { Duplex } from 'node:stream';
import path from 'node:path';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTempProject,
  getTestDataDir,
  launchApp,
} from './helpers';

const SUITE = 'phone-link';

/** One WebSocket the app opened to the relay. */
interface Dial {
  isOpen: boolean;
  /** Which line of the relay it asked for. A code has its own. */
  slot: string | null;
  socket: Duplex;
}

interface StandInRelay {
  url: string;
  dials: Dial[];
  end(): Promise<void>;
}

/** Takes every WebSocket and says nothing on it, and answers the health question of the Test button. */
async function startRelay(): Promise<StandInRelay> {
  const dials: Dial[] = [];
  const server = createServer((_request, response) => {
    response.writeHead(200, { 'content-type': 'application/json' });
    response.end(JSON.stringify({ version: 'stand-in' }));
  });
  server.on('upgrade', (request, socket: Duplex) => {
    const slot = new URL(request.url ?? '/', 'ws://127.0.0.1').searchParams.get('slot');
    const dial: Dial = { isOpen: true, slot, socket };
    dials.push(dial);
    const accept = createHash('sha1')
      .update(`${String(request.headers['sec-websocket-key'])}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
      .digest('base64');
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    const gone = (): void => {
      dial.isOpen = false;
      socket.end();
    };
    // The low half of the first byte says what a frame is. 8 closes.
    socket.on('data', (bytes: Buffer) => { if ((bytes[0] & 0x0f) === 8) gone(); });
    socket.on('end', gone);
    socket.on('error', gone);
    socket.on('close', gone);
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address() as AddressInfo;
  return {
    url: `ws://127.0.0.1:${port}/`,
    dials,
    async end() {
      for (const dial of dials) dial.socket.destroy();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    },
  };
}

const statusOf = (page: Page) => page.evaluate(() => window.electronAPI.mobile.getStatus());

const startPairing = (page: Page) => page.evaluate(async () => (await window.electronAPI.mobile.startPairing()).qrUri);

const switchLink = (page: Page, enabled: boolean, relayUrl: string) => page.evaluate(
  async (wanted) => {
    await window.electronAPI.config.set({ mobileBridge: { enabled: wanted.enabled, relayMode: 'custom', relayUrl: wanted.relayUrl } });
  },
  { enabled, relayUrl },
);

test('the phone link calls its relay only for a pairing with the switch on, and hangs up on cancel and on switching off', async () => {
  test.setTimeout(90_000);
  cleanupTestDataDir(SUITE);
  const profile = getTestDataDir(SUITE);
  const identity = path.join(profile, 'mobile-bridge-identity.json');
  let relay: StandInRelay | undefined;
  let app: Awaited<ReturnType<typeof launchApp>>['app'] | undefined;

  try {
    relay = await startRelay();
    const { url, dials } = relay;
    writeFileSync(path.join(profile, 'config.json'), JSON.stringify({
      mobileBridge: { enabled: false, relayMode: 'custom', relayUrl: url },
    }));
    const launched = await launchApp({ dataDir: profile });
    app = launched.app;
    const { page } = launched;
    await createProject(page, SUITE, createTempProject(SUITE));

    /** A request that reaches the relay after all the app did before it. */
    const askRelay = async (): Promise<void> => {
      const answer = await page.evaluate((address) => window.electronAPI.mobile.testRelay(address), url);
      expect(answer.reachable, 'the stand-in relay answers the app').toBe(true);
    };

    let canStoreKeys = false;
    await test.step('switched off, looking at the link makes no key and calls nobody, and no code is given', async () => {
      await page.getByTestId('settings-button').click();
      await page.getByRole('button', { name: 'Mobile Devices', exact: true }).click();
      await expect(page.getByRole('switch', { name: 'Mobile bridge' })).toBeVisible();
      const status = await statusOf(page);
      expect(status.enabled).toBe(false);
      expect(status.pairingInProgress).toBe(false);
      expect(status.relayUrl).toBe(url);
      canStoreKeys = status.secureStorageAvailable;
      expect(await page.evaluate(() => window.electronAPI.mobile.listDevices())).toEqual([]);
      await expect(startPairing(page)).rejects.toThrow(/Mobile bridge is not enabled/);
      await askRelay();
      expect(dials).toHaveLength(0);
      expect(existsSync(identity)).toBe(false);
    });

    // The port has a store for keys in the container. 0.74.0 finds no keyring there.
    if (process.env.PORT_SPEC_PROGRAM !== 'original') expect(canStoreKeys).toBe(true);

    if (!canStoreKeys) {
      await test.step('with no secure storage, switched on, no pairing starts and nobody is called', async () => {
        await switchLink(page, true, url);
        await expect(startPairing(page)).rejects.toThrow(/secure storage is unavailable/);
        await askRelay();
        expect(dials).toHaveLength(0);
        expect((await statusOf(page)).pairingInProgress).toBe(false);
      });
      return;
    }

    await test.step('switched on with no phone paired, nobody is called until a pairing is asked for', async () => {
      await switchLink(page, true, url);
      await askRelay();
      expect(dials).toHaveLength(0);
      expect((await statusOf(page)).enabled).toBe(true);
      expect(await startPairing(page)).not.toBe('');
      await expect.poll(() => dials.length).toBe(1);
      expect(dials[0].isOpen).toBe(true);
      expect((await statusOf(page)).pairingInProgress).toBe(true);
      expect(existsSync(identity)).toBe(true);
    });

    await test.step('cancel hangs up the line of the code', async () => {
      await page.evaluate(() => window.electronAPI.mobile.cancelPairing());
      await expect.poll(() => dials[0].isOpen).toBe(false);
      expect((await statusOf(page)).pairingInProgress).toBe(false);
      await askRelay();
      expect(dials).toHaveLength(1);
    });

    await test.step('switching off in the middle of a pairing hangs up, and no new code is given', async () => {
      await startPairing(page);
      await expect.poll(() => dials.length).toBe(2);
      expect(dials[1].isOpen).toBe(true);
      // Not the cancelled code calling again.
      expect(dials[1].slot).not.toBe(dials[0].slot);
      await switchLink(page, false, url);
      await expect.poll(() => dials[1].isOpen).toBe(false);
      const status = await statusOf(page);
      expect(status.enabled).toBe(false);
      expect(status.pairingInProgress).toBe(false);
      await expect(startPairing(page)).rejects.toThrow(/Mobile bridge is not enabled/);
      await askRelay();
      expect(dials).toHaveLength(2);
    });
  } finally {
    await closeApp(app);
    await relay?.end();
    cleanupTempProject(SUITE);
    cleanupTestDataDir(SUITE);
  }
});
