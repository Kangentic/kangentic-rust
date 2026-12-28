// The announcements: asking for the feed, keeping it, and telling the page.
import fs from 'node:fs';
import path from 'node:path';
import { mock } from 'node:test';
import { initAnnouncements, stopAnnouncementTimers, updateAnnouncementsWindow } from '../../../../../src/main/announcements';
import { readArchive } from '../../../../../src/main/announcements-archive';
import { PATHS } from '../../../../../src/main/config/paths';
import { provideElectron } from './electron';

type Step = [action: string, value: unknown];

async function announcements(settings: { url?: string; isTest?: boolean }, steps: Step[]): Promise<unknown[]> {
  const handlers = new Map<string, (event: unknown, ...values: unknown[]) => unknown>();
  provideElectron({
    app: { getVersion: () => '0.74.0' },
    ipcMain: { handle: (channel: string, handler: (event: unknown, ...values: unknown[]) => unknown) => { handlers.set(channel, handler); } },
  });
  const file = PATHS.announcementsArchiveFile;
  fs.rmSync(file, { force: true });
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: 1_785_000_000_000 });
  const realFetch = globalThis.fetch;
  const realTimeout = AbortSignal.timeout;
  let answer: () => unknown = () => { throw new Error('no network'); };
  let asked: string[] = [];
  let sent: unknown[] = [];
  globalThis.fetch = (async (url: string) => { asked.push(url); return answer(); }) as never;
  AbortSignal.timeout = (() => undefined) as never;
  if (settings.url !== undefined) process.env.KANGENTIC_ANNOUNCEMENTS_URL = settings.url;
  const realMode = process.env.NODE_ENV;
  if (settings.isTest) process.env.NODE_ENV = 'test';
  else delete process.env.NODE_ENV;
  const newWindow = (name: string): { destroyed: boolean } => {
    const made = { destroyed: false, isDestroyed: () => made.destroyed, webContents: { send: (channel: string, ...values: unknown[]) => { sent.push([name, channel, values]); } } };
    return made;
  };
  let window = newWindow('first');
  const settle = async (): Promise<void> => { for (let turn = 0; turn < 20; turn += 1) await Promise.resolve(); };
  const seen: unknown[] = [];
  // The original keeps the last feed for as long as it runs. This one has nothing for this app, so each story starts anew.
  try {
    for (const [action, value] of [['reset', null] as Step, ...steps]) {
      if (action === 'reset') {
        if (settings.isTest) continue;
        answer = () => ({ ok: true, json: async () => ({ announcements: [] }) });
        initAnnouncements(window as never);
        mock.timers.tick(10_000);
        await settle();
        stopAnnouncementTimers();
        fs.rmSync(file, { force: true });
        mock.timers.setTime(1_785_000_000_000);
        answer = () => { throw new Error('no network'); };
        asked = [];
        sent = [];
        continue;
      }
      if (action === 'init') initAnnouncements(window as never);
      if (action === 'window') { window = newWindow('second'); updateAnnouncementsWindow(window as never); }
      if (action === 'destroy') window.destroyed = true;
      if (action === 'stop') stopAnnouncementTimers();
      if (action === 'read') handlers.get('announcements:markRead')?.({}, value);
      if (action === 'file') {
        fs.mkdirSync(path.dirname(file), { recursive: true });
        fs.writeFileSync(file, value as string);
      }
      if (action === 'feed') answer = () => ({ ok: true, json: async () => value });
      if (action === 'status') answer = () => ({ ok: false, status: value });
      if (action === 'offline') answer = () => { throw new Error('fetch failed'); };
      if (action === 'pass') {
        // One check at a time, so that each ends before the next begins.
        let left = value as number;
        while (left > 0) {
          const part = Math.min(left, 10_000);
          mock.timers.tick(part);
          left -= part;
          await settle();
        }
      }
      seen.push({ asked, sent, history: readArchive(file), file: fs.existsSync(file) ? fs.readFileSync(file, 'utf-8') : null });
      asked = [];
      sent = [];
    }
    return seen;
  } finally {
    stopAnnouncementTimers();
    fs.rmSync(file, { force: true });
    globalThis.fetch = realFetch;
    AbortSignal.timeout = realTimeout;
    delete process.env.KANGENTIC_ANNOUNCEMENTS_URL;
    if (realMode === undefined) delete process.env.NODE_ENV;
    else process.env.NODE_ENV = realMode;
    mock.timers.reset();
  }
}

const item = (id: string, more: Record<string, unknown> = {}): Record<string, unknown> => ({ id, title: `Title ${id}`, body: `Body ${id}`, ...more });
const feed = (...items: unknown[]): Step => ['feed', { announcements: items }];
const HOURS = 4 * 60 * 60 * 1000;
const entry = (id: string, more: Record<string, unknown> = {}): Record<string, unknown> => ({
  announcement: item(id), firstSeenAt: '2026-01-01T00:00:00.000Z', readAt: null, ...more,
});

export default {
  announcements: {
    call: announcements,
    files: {},
    inputs: [
      [{}, [
        ['init', null], ['pass', 9999], ['pass', 1], feed(item('a'), item('b', { priority: 5, links: [{ label: 'Read', url: 'https://example.com' }] })),
        ['pass', HOURS - 1], ['pass', 1], ['pass', HOURS], ['read', 'a'], ['read', 'a'], ['read', 'nobody'], feed(item('c'), item('a', { title: 'New title' })),
        ['pass', HOURS], ['status', 503], ['pass', HOURS], ['offline', null], ['pass', HOURS], ['feed', { nothing: true }], ['pass', HOURS], feed(),
        ['pass', HOURS], ['stop', null], ['pass', HOURS * 2],
      ]],
      [{ url: 'http://127.0.0.1:9/feed.json' }, [
        ['init', null], feed(item('mac', { platforms: ['darwin'] }), item('win', { platforms: ['win32'] }), item('later', { publishedAt: '2030-01-01T00:00:00Z' }),
          item('over', { expiresAt: '2026-01-01T00:00:00Z' }), item('newer', { minVersion: '0.75.0' }), { id: 'broken' }),
        ['destroy', null], ['pass', 10_000], ['window', null], feed(item('b')), ['pass', HOURS],
      ]],
      [{ url: '' }, [['init', null], ['stop', null], ['pass', HOURS], ['init', null], ['pass', 10_000]]],
      [{ isTest: true }, [feed(item('a')), ['init', null], ['pass', HOURS], ['file', JSON.stringify([entry('a')])], ['read', 'a']]],
      [{}, [
        ['file', 'not json'], ['file', '{"a":1}'], ['file', 'null'], ['file', ''],
        ['file', JSON.stringify([
          entry('a'), entry('b', { readAt: undefined }), entry('c', { readAt: '' }), entry('d', { readAt: 5 }), entry('e', { firstSeenAt: '' }),
          entry('f', { firstSeenAt: 7 }), { announcement: { id: 'g' }, firstSeenAt: 'x', readAt: null }, null, 'text', entry('h', { readAt: 'yesterday', more: 1 }),
        ])], ['read', 'c'],
      ]],
    ],
  },
};
