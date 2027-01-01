import { englishText } from '../../../../../src/shared/i18n/english';
import { COMMAND_TERMINAL_NOTIFICATION_TASK_ID } from '../../../../../src/shared/notifications/notification-constants';
import * as notifications from '../../../../../src/shared/notifications/notification-settings';
import * as popOut from '../../../../../src/shared/pop-out/pop-out';
import type { PopOutDescriptor } from '../../../../../src/shared/pop-out/pop-out';
import * as feeds from '../../../../../src/shared/release/announcements';
import type { Announcement, AnnouncementArchiveEntry } from '../../../../../src/shared/release/announcements';
import * as releaseUrls from '../../../../../src/shared/release/release-urls';
import { compareVersions } from '../../../../../src/shared/release/version-compare';
import * as held from '../../../../../src/shared/remote/host-held';
import { DEFAULT_CONFIG, type NotificationConfig, type NotificationSound, type ShellPaneOwner } from '../../../../../src/shared/types';
import liveFeed from '../../../../../announcements.json';
import { constant, each, pairs } from './helpers';

const task = { taskId: 't1', projectId: 'p1' };
const file = { ...task, filePath: 'src/a b/c.ts', projectPath: '/mock/project', baseBranch: 'main', status: 'M' as const, binary: false, taskDisplayId: 12, taskTitle: 'Fix the  parser ' };
const descriptors: PopOutDescriptor[] = [
  { kind: 'stats', params: {} }, { kind: 'monitor', params: {} }, { kind: 'knowledge-graph', params: {} }, { kind: 'workflows', params: {} }, { kind: 'workflows', params: { homeProjectId: 'p1', workflowId: 'w1' } },
  { kind: 'changes', params: task }, { kind: 'browser', params: task }, { kind: 'browser', params: { projectId: 'p1', taskId: 'command-terminal::p1::slot-2' } }, { kind: 'shell', params: { projectId: 'p1', taskId: 'command-terminal.slot-1' } },
  { kind: 'changes-file', params: file }, { kind: 'changes-file', params: { ...file, filePath: 'top.ts', scope: 'staged', commitOid: 'abc' } }, { kind: 'changes-file', params: { ...file, filePath: 'dir/' } }, { kind: 'changes-file', params: { ...file, filePath: '' } },
  { kind: 'command-terminal', params: { projectId: 'p1', projectName: 'My {board}' } }, { kind: 'task-detail', params: { ...task, taskDisplayId: 7, taskTitle: 'é' } },
];
const instanceKeys = [
  '', 'stats', 'monitor:p1:t1', 'changes:p1:t1', 'changes:p1:t1:extra', 'changes:p1', 'changes::t1', 'changes:p1:', 'changes:p1::x', 'bogus:p1:t1', 'browser:p1:command-terminal::p1::slot-2', 'browser:p1::x', 'browser:p1:', 'changes-file:p1:t1:src/a:b.ts',
  'command-terminal:p1', 'command-terminal:p1:t1', 'command-terminal:', 'command-terminal', 'bogus:p1', 'task-detail:p:t', 'shell:p1:command-terminal.slot:3',
];
const seed = { filePath: 'a.ts', original: 'one', modified: 'two', language: 'typescript' };

const NOW = new Date('2026-08-04T12:00:00.000Z');
const announcement = (changes: Partial<Announcement>): Announcement => ({ id: 'a1', title: 'Title', body: 'Body', links: [], ...changes });
const entry = (id: string, readAt: string | null = null): AnnouncementArchiveEntry => ({ announcement: announcement({ id }), firstSeenAt: '2026-07-01T00:00:00.000Z', readAt });
const rawAnnouncements: unknown[] = [
  null, 1, 'x', [], {}, { id: 'a', title: 'T', body: 'B' }, { id: ' ', title: 'T', body: 'B' }, { id: 'a', title: '\uFEFF\n', body: 'B' }, { id: 'a', title: 'T', body: 1 }, { id: ' a ', title: 'T', body: 'B', extra: { x: 1 }, links: 'no', platforms: 'no', priority: '1' },
  { id: 'a', title: 'T', body: 'B', links: [{ label: 'Ok', url: 'https://example.com', qr: true }, { label: 'x', url: 'http://example.com' }, { label: 'x', url: 'HTTPS://example.com' }, { label: 'NoUrl' }, null, 'x', [], { label: 'x', url: 'https://', qr: 'yes' }] },
  { id: 'a', title: 'T', body: 'B', sections: [{ heading: 'Real', body: 'content' }, {}, 'x', null, [], { links: [{ label: 'L', url: 'https://example.com' }] }, { heading: '', body: '  ' }, { heading: 1, links: [{}] }] },
  { id: 'a', title: 'T', body: 'B', sections: [{}] }, { id: 'a', title: 'T', body: 'B', platforms: ['win32', 'fuchsia', 1, null] }, { id: 'a', title: 'T', body: 'B', platforms: ['fuchsia'] }, { id: 'a', title: 'T', body: 'B', platforms: [] },
  { priority: -1.5, expiresAt: 'x', publishedAt: '', maxVersion: '2', minVersion: ' 1', body: 'B', title: 'T', id: 'a' }, { id: 'a', title: 'T', body: 'B', priority: 0 }, { id: 'a', title: 'T', body: 'B', priority: null, minVersion: null },
];
const dates = [
  '2026-08-04T12:00:00Z', '2026-08-04T12:00:00.000Z', '2026-08-04T12:00:00.0009Z', '2026-08-04T12:00:00.001Z', '2026-08-04T12:00:00.1Z', '2026-08-04T12:00Z', '2026-08-04T14:00:00+02:00', '2026-08-04T06:29:59.999-05:30', '2026-08-04', '2026-08-05', '2026-08', '2026', '2027',
  'not-a-date', '', '2026-13-01', '2026-02-29', '2026-00-10', '2026-08-04T23:60:00Z', '2026-08-04T11:59:60Z', '1969-12-31T23:59:59.999Z', '0001-01-01', '9999-12-31T23:59:59.999Z', '2026-02-30T01:00:00Z', '2026-04-31',
  '2026-08-32', '2026-08-00', '2026-08-04T24:00:00Z', '2026-08-04T24:00:00.000+01:00', '2026-08-04T24:00:01Z', '2026-08-04T24:01Z', '2026-08-04T24:00:00.001Z', '2026-08-04T25:00:00Z', '2026-08-04T12:00:00+24:00', '2026-12-31T24:00Z', '2024-02-29', '2026-08-04T12:00:00', '2026-08-04T12:00:01',
];
const versions = ['', '1', '1.2', '1.2.0', '1.2.3', 'v1.2.3', 'V1.2.3', 'vv1.2.3', '1.10.0', '1.2.3-beta.1', '1.2.3-beta.2', '1.2.3-beta.10', '1.2.3-beta', '1.2.3-1', '1.2.3-01', '1.2.3-alpha', '1.2.3-', '1.2.3+build.7', '1.2.3-beta+5', '0.4.0', ' 1.2', '1.x.3', '1.2rc.3', '1.2.3-🚀', '1.2.3-\uFFFD'];
const hugeVersion = '9'.repeat(400);

const settings = (changes: Partial<NotificationConfig>): NotificationConfig => ({ ...DEFAULT_CONFIG.notifications, ...changes });
const customSounds = { ...DEFAULT_CONFIG.notifications.sounds, onAgentIdle: 'custom', onAgentCrash: 'gong' } as NotificationConfig['sounds'];
const notificationSettings = [
  settings({}), settings({ muted: true }), settings({ sounds: customSounds }), settings({ sounds: customSounds, customSounds: { onAgentIdle: 'ding.wav' } as NotificationConfig['customSounds'] }),
  settings({ sounds: customSounds, customSounds: { onAgentIdle: '' } as NotificationConfig['customSounds'] }), settings({ sounds: {} as NotificationConfig['sounds'] }), settings({ muted: true, sounds: {} as NotificationConfig['sounds'] }),
  settings({ muted: true, appBadge: !DEFAULT_CONFIG.notifications.appBadge, cooldownSeconds: 7, toasts: { ...DEFAULT_CONFIG.notifications.toasts, durationSeconds: 9, maxCount: 1 } }),
];

/** Recorded below `newer/`: a task's window hears one more push than in 0.74.0. */
export const windowSurfaces = {
  'pop-out-surfaces': constant(
    popOut.POPOUT_KINDS.map((kind) => {
      const { scope, title, defaultBounds, minSize, needsWebview, channels, maxInstances, prewarm } = popOut.POP_OUT_SURFACES[kind];
      return { kind, scope, title: englishText(title), defaultBounds, minSize, needsWebview, channels, maxInstances: maxInstances ?? null, prewarm: prewarm ?? false, global: popOut.isGlobalPopOutKind(kind), project: popOut.isProjectPopOutKind(kind) };
    }),
  ),
};

export default {
  'from-base64': {
    call: (text: string) => [...Buffer.from(text, 'base64')],
    inputs: ['', 'YWJj', 'YWI=', 'YQ==', 'YQ', 'YQ==YQ==', 'a', 'YWJjZ', 'Y W\nJj', '-_-_', '+/+/', 'YW!Jj', 'é', 'YWJjé', 'YR==', '=YQ'].map((text) => [text]),
  },
  'number-of-text': {
    call: (text: string) => String(Number(text)),
    inputs: each(['', ' ', ' 12 ', '1.5', '.5', '5.', '.', '1e3', '1E-2', 'e3', '+7', '-7', '+-7', '--7', '0x1F', '0XfF', '0x', '0xG', '-0x1', '0o17', '0O7', '0o8', '0b101', '0B2', 'Infinity', '+Infinity', '-Infinity', 'inf', 'infinity', 'nan', 'NaN', '1_000', '1,5', '12px', '\u{FEFF}3\u{A0}', '9007199254740993', '1e400']),
  },
  'is-truthy': { call: (value: unknown) => Boolean(value), inputs: each([null, false, true, 0, -1, 0.5, '', ' ', '0', [], [0], {}, { a: null }]) },
  'cut-text': {
    // A half of an emoji becomes U+FFFD when it is written.
    call: (text: string, units: number) => Buffer.from(text.slice(0, units)).toString(),
    inputs: [0, 1, 2, 3, 4, 5, 9].flatMap((units) => ['', 'ab', 'a🚀é', '🚀🚀'].map((text) => [text, units])),
  },
  'date-parse': { call: (text: string) => Date.parse(text), inputs: each(dates) },
  'date-parse-local': {
    call: (text: string) => Date.parse(text),
    timeZone: 'America/New_York',
    // The clock skips 02:30 on 8 March and shows 01:30 twice on 1 November.
    inputs: each([
      '2026-08-04T12:00:00', '2026-01-04T12:00', '2026-08-04', '2026', '2026-08-04T12:00:00Z', '2026-08-04T12:00:00.123', '2026-03-08T01:59:59.999', '2026-03-08T02:30:00', '2026-03-08T03:00:00', '2026-11-01T00:59:59', '2026-11-01T01:30:00',
      '2026-11-01T02:00:00', '2026-02-30T01:00:00', '2026-03-07T24:00:00', '2026-08T12:00', '2026T12:00', '9999-12-31T23:59:59', '9999-12-31T24:00:00', '2026-08-04T12', '2026-08-04 12:00Z x',
    ]),
  },
  'pop-out-constants': constant([popOut.POPOUT_ARG_PREFIX, popOut.POPOUT_WARM_ARG_PREFIX, popOut.CHANGES_FILE_SEED_MAX_CHARS, popOut.DICTATION_CHANNELS]),
  'is-pop-out-kind': { call: popOut.isPopOutKind, inputs: each(['stats', 'changes-file', '', 'Stats', 'task', 'changesfile']) },
  'pop-out-windows': {
    call: (descriptor: PopOutDescriptor) => [popOut.popOutInstanceKey(descriptor.kind, descriptor.params), englishText(popOut.resolveSurfaceTitle(popOut.POP_OUT_SURFACES[descriptor.kind], descriptor.params))],
    inputs: each(descriptors),
  },
  'parse-pop-out-keys': { call: (key: string) => [popOut.parsePopOutInstanceKey(key), popOut.parseProjectPopOutInstanceKey(key)], inputs: each(instanceKeys) },
  'shell-pop-out-params': {
    call: (projectId: string, owner: ShellPaneOwner) => {
      const params = popOut.shellPopOutParams(projectId, owner);
      return [params.projectId, params.taskId, popOut.shellPaneOwnerFromPopOutParams(params)];
    },
    inputs: [['p1', { kind: 'task', taskId: 't1' }], ['p1', { kind: 'command-terminal', slot: 'slot.2' }], ['p1', { kind: 'command-terminal', slot: '' }], ['p1', { kind: 'task', taskId: 'command-terminal.x' }]],
  },
  'changes-file-seed': {
    call: popOut.isChangesFileSeedFor,
    inputs: each<unknown>([seed, { ...seed, extra: 1 }, { ...seed, filePath: 'b.ts' }, { ...seed, original: 1 }, { ...seed, language: undefined }, null, 'x', [], ['a.ts', 'one', 'two', 'typescript'], {}, { ...seed, original: 'a'.repeat(255_997) }, { ...seed, original: 'a'.repeat(255_998) }, { ...seed, original: '🚀'.repeat(127_999) }]).map(
      ([value]): [unknown, string] => [value, 'a.ts'],
    ),
  },
  'format-task-anchor': { call: popOut.formatTaskAnchor, inputs: [[42, 'Fix the thing'], [7, '  spaced  ']] },
  'task-detail-pop-out-key': { call: popOut.taskDetailPopOutKey, inputs: [['p', 't']] },

  'host-held': {
    call: (detail: string | null) => [held.hostHeldSentence(detail ?? ''), held.hostHeldByAnotherInstallation(detail), held.ownerLabelHoldingHost(detail)],
    inputs: each([null, '', 'This host is in use by another Kangentic installation (', 'This host is in use by another Kangentic installation (a).', 'x This host is in use by another Kangentic installation (a (b).) c). y', 'This host is in use by another Kangentic installation ().', 'in use by another Kangentic installation',
      ').This host is in use by another Kangentic installation (a']),
  },
  'host-held-constants': constant([held.HOST_HELD_BY_ANOTHER_INSTALLATION, held.HOST_CONNECTION_NOT_UP]),

  'notification-constants': constant([
    COMMAND_TERMINAL_NOTIFICATION_TASK_ID, notifications.NOTIFICATION_EVENT_KEYS, notifications.BUILT_IN_SOUNDS, notifications.CUSTOM_SOUND_EXTENSIONS, notifications.CUSTOM_SOUND_MAX_BYTES, notifications.EVENT_SOUND_MAX_MS,
  ]),
  'notification-settings': {
    call: (config: NotificationConfig) => [notifications.effectiveNotificationConfig(config), notifications.NOTIFICATION_EVENT_KEYS.map((key) => notifications.resolveEventSound(config, key) ?? null)],
    inputs: each(notificationSettings),
  },
  'desktop-sound-plan': { call: notifications.desktopSoundPlan, inputs: pairs([undefined, 'off', 'system', 'chime', 'custom', 'gong' as NotificationSound], [true, false]) },

  'release-urls': { call: releaseUrls.releasePageUrl, inputs: [[], [''], ['0.74.0'], ['1.0.0-beta.1+é /x'], ['1.0.0_!~*\'()']] },
  'compare-versions': { call: (left: string, right: string) => [Math.sign(compareVersions(left, right)), feeds.compareVersions(left, right)], inputs: [...pairs(versions, versions), [hugeVersion, '1'], ['1', hugeVersion]] },
  'announcement-constants': constant([feeds.ANNOUNCEMENTS_URL, feeds.ANNOUNCEMENT_ARCHIVE_CAP]),
  'parse-announcement': { call: feeds.parseAnnouncement, inputs: each(rawAnnouncements) },
  'parse-announcements-feed': { call: feeds.parseAnnouncementsFeed, inputs: each<unknown>([null, 'x', [], {}, { announcements: 'x' }, { announcements: rawAnnouncements }, { schemaVersion: 9, announcements: [] }, liveFeed]) },
  'select-active-announcements': {
    call: (feed: Announcement[], appVersion: string, platform: string) => feeds.selectActiveAnnouncements(feed, { appVersion, platform: platform as NodeJS.Platform, now: NOW }).map((active) => active.id),
    inputs: [
      ...dates.map((date): [Announcement[], string, string] => [[announcement({ id: 'published', publishedAt: date }), announcement({ id: 'expires', expiresAt: date })], '0.32.1', 'win32']),
      ...['win32', 'darwin', 'freebsd'].map((platform): [Announcement[], string, string] => [[announcement({ id: 'win', platforms: ['win32'] }), announcement({ id: 'both', platforms: ['darwin', 'win32'] }), announcement({ id: 'none', platforms: [] }), announcement({ id: 'all' })], '0.32.1', platform]),
      ...['0.32.1', '0.33.0', '0.32.1-beta.1', 'dev'].map((version): [Announcement[], string, string] => [
        [announcement({ id: 'below-min', minVersion: '0.33.0' }), announcement({ id: 'at-min', minVersion: '0.32.1' }), announcement({ id: 'at-max', maxVersion: '0.32.1' }), announcement({ id: 'above-max', maxVersion: '0.32.0' }), announcement({ id: 'Any' })], version, 'linux',
      ]),
      [
        [
          announcement({ id: 'old-high', priority: 5, publishedAt: '2026-07-01T00:00:00Z' }), announcement({ id: 'new-low', publishedAt: '2026-08-02T00:00:00Z' }), announcement({ id: 'newer-low', publishedAt: '2026-08-03T00:00:00Z' }), announcement({ id: 'tie-b' }),
          announcement({ id: 'tie-B' }), announcement({ id: 'Tie-a' }), announcement({ id: 'tie-a', priority: 0 }), announcement({ id: 'negative', priority: -1 }), announcement({ id: 'before-1970', publishedAt: '1960-01-01' }),
        ],
        '1', 'linux',
      ],
    ],
  },
  'append-to-archive': {
    call: (existing: AnnouncementArchiveEntry[], active: Announcement[], cap?: number) => (cap === undefined ? feeds.appendToArchive(existing, active, NOW) : feeds.appendToArchive(existing, active, NOW, cap)),
    inputs: [
      [[], []], [[], [announcement({ id: 'a' }), announcement({ id: 'b' })]], [[entry('b', '2026-07-02T00:00:00.000Z'), entry('c')], [announcement({ id: 'a' }), announcement({ id: 'b', title: 'New' })]],
      [[entry('c')], [announcement({ id: 'a', title: 'first' }), announcement({ id: 'b' }), announcement({ id: 'a', title: 'second' })]], [[entry('c'), entry('c')], [announcement({ id: 'c', title: '1' }), announcement({ id: 'c', title: '2' })]],
      [[entry('c'), entry('d')], [announcement({ id: 'a' }), announcement({ id: 'b' })], 3], [[entry('c')], [announcement({ id: 'a' })], 0], [Array.from({ length: 50 }, (_unused, index) => entry(`old-${index}`)), [announcement({ id: 'a' })]],
    ],
  },
  'mark-archive-entry-read': {
    call: (entries: AnnouncementArchiveEntry[], id: string) => {
      const marked = feeds.markArchiveEntryRead(entries, id, NOW);
      return [marked, marked !== entries, feeds.countUnreadAnnouncements(marked)];
    },
    inputs: pairs([[], [entry('a'), entry('b', '2026-07-02T00:00:00.000Z'), entry('a')]], ['a', 'b', 'c']),
  },
};
