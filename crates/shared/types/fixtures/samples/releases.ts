import type { Announcement, AnnouncementArchiveEntry, AnnouncementLink, AnnouncementPlatform, AnnouncementSection, AnnouncementsChangedPayload } from '../../../../../src/shared/release/announcements';
import type { ReleaseHistoryEntry, ReleaseHistoryResult, UpdateBlockedInfo, UpdatePhase, UpdateStatus } from '../../../../../src/shared/types';

export const samples = {
  UpdateBlockedInfo: [
    { message: 'text 6', installCommand: 'text 7', downloadUrl: 'text 8' },
    { message: 'text 9' },
  ] satisfies UpdateBlockedInfo[],
  UpdateStatus: [
    { phase: 'blocked', passwordRequired: true, supported: true, version: 'text 0', releaseNotes: 'text 1', releaseDate: 'text 2', lastCheckedAt: 'text 3', waitingAgentCount: 1.5, blocked: { message: 'text 4', installCommand: 'text 5', downloadUrl: 'text 6' } },
    { phase: 'idle', passwordRequired: false, supported: false },
  ] satisfies UpdateStatus[],
  ReleaseHistoryEntry: [
    { version: 'text 7', publishedAt: 'text 8', body: 'text 9' },
    { version: 'text 0', publishedAt: 'text 1', body: 'text 2' },
  ] satisfies ReleaseHistoryEntry[],
  ReleaseHistoryResult: [
    { ok: true, releases: [{ version: 'text 3', publishedAt: 'text 4', body: 'text 5' }] },
    { ok: true, releases: [] },
    { ok: false },
  ] satisfies ReleaseHistoryResult[],
  AnnouncementLink: [
    { label: 'text 6', url: 'text 7', qr: true },
    { label: 'text 8', url: 'text 9' },
  ] satisfies AnnouncementLink[],
  AnnouncementSection: [
    { heading: 'text 0', body: 'text 1', links: [{ label: 'text 2', url: 'text 3', qr: true }] },
    {  },
  ] satisfies AnnouncementSection[],
  Announcement: [
    { id: 'text 4', title: 'text 5', body: 'text 6', links: [{ label: 'text 7', url: 'text 8', qr: true }], sections: [{ heading: 'text 9', body: 'text 0', links: [{ label: 'text 1', url: 'text 2', qr: true }] }], minVersion: 'text 3', maxVersion: 'text 4', platforms: ['linux'], publishedAt: 'text 5', expiresAt: 'text 6', priority: 1.5 },
    { id: 'text 7', title: 'text 8', body: 'text 9', links: [] },
  ] satisfies Announcement[],
  AnnouncementArchiveEntry: [
    { announcement: { id: 'text 0', title: 'text 1', body: 'text 2', links: [{ label: 'text 3', url: 'text 4', qr: true }], sections: [{ heading: 'text 5', body: 'text 6', links: [{ label: 'text 7', url: 'text 8', qr: true }] }], minVersion: 'text 9', maxVersion: 'text 0', platforms: ['linux'], publishedAt: 'text 1', expiresAt: 'text 2', priority: 1.5 }, firstSeenAt: 'text 3', readAt: 'text 4' },
    { announcement: { id: 'text 5', title: 'text 6', body: 'text 7', links: [] }, firstSeenAt: 'text 8', readAt: null },
  ] satisfies AnnouncementArchiveEntry[],
  AnnouncementsChangedPayload: [
    { history: [{ announcement: { id: 'text 9', title: 'text 0', body: 'text 1', links: [{ label: 'text 2', url: 'text 3', qr: true }], sections: [{ heading: 'text 4', body: 'text 5', links: [] }], minVersion: 'text 6', maxVersion: 'text 7', platforms: ['linux'], publishedAt: 'text 8', expiresAt: 'text 9', priority: 1.5 }, firstSeenAt: 'text 0', readAt: 'text 1' }] },
    { history: [] },
  ] satisfies AnnouncementsChangedPayload[],
};

export const values = {
  UpdatePhase: Object.keys({ idle: true, checking: true, downloading: true, ready: true, waiting: true, 'up-to-date': true, blocked: true } satisfies Record<UpdatePhase, true>),
  AnnouncementPlatform: Object.keys({ win32: true, darwin: true, linux: true } satisfies Record<AnnouncementPlatform, true>),
};
