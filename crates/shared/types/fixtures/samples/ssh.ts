import type { ProjectRemote, SshClearHostDataResult, SshClientStatus, SshConfigHost, SshDirectoryEntry, SshDirectoryListing, SshHost, SshHostAddInput, SshHostConnectionState, SshHostCreateInput, SshHostKeyProbe, SshHostProgram, SshHostStatus, SshHostUpdateInput, SshRemoteFolderProbe, SshSignIn, ValueLocation } from '../../../../../src/shared/types';

export const samples = {
  ProjectRemote: [
    { hostId: 'text 0', path: 'text 1' },
    { hostId: 'text 2', path: 'text 3' },
  ] satisfies ProjectRemote[],
  SshHost: [
    { id: 'text 4', name: 'text 5', destination: 'text 6', key_path: 'text 7', key_created: true, created_at: 'text 8', removed_at: 'text 9', reveal_pending: true },
    { id: 'text 0', name: 'text 1', destination: 'text 2', key_path: null, key_created: false, created_at: 'text 3', removed_at: null, reveal_pending: false },
  ] satisfies SshHost[],
  SshHostStatus: [
    { host: { id: 'text 4', name: 'text 5', destination: 'text 6', key_path: 'text 7', key_created: true, created_at: 'text 8', removed_at: 'text 9', reveal_pending: true }, state: 'stopped', detail: 'text 0', since: 'text 1', projectCount: 1.5 },
    { host: { id: 'text 2', name: 'text 3', destination: 'text 4', key_path: null, key_created: false, created_at: 'text 5', removed_at: null, reveal_pending: false }, state: 'connecting', detail: null, since: null, projectCount: 0 },
  ] satisfies SshHostStatus[],
  SshHostProgram: [
    { version: 'text 6', appVersion: 'text 7', startedAt: 'text 8', liveSessions: 1.5, installedVersions: ['text 9'] },
    { version: null, appVersion: null, startedAt: 'text 0', liveSessions: 0, installedVersions: [] },
  ] satisfies SshHostProgram[],
  SshClientStatus: [
    { found: true, version: 'text 1', error: 'text 2' },
    { found: false, version: null, error: null },
  ] satisfies SshClientStatus[],
  SshHostKeyProbe: [
    { hostname: 'text 3', port: 1.5, keyType: 'text 4', fingerprint: 'text 5', previousFingerprint: 'text 6' },
    { hostname: 'text 7', port: 0, keyType: 'text 8', fingerprint: 'text 9' },
    { hostname: 'text 7', port: 0, keyType: 'text 8', fingerprint: 'text 9', previousFingerprint: null },
  ] satisfies SshHostKeyProbe[],
  SshSignIn: [
    { method: 'config' },
    { method: 'key-file', keyFilePath: 'text 0' },
    { method: 'key-file', keyFilePath: 'text 1' },
    { method: 'create-key', password: 'text 2' },
    { method: 'create-key', password: 'text 3' },
  ] satisfies SshSignIn[],
  SshHostAddInput: [
    { name: 'text 4', destination: 'text 5', signIn: { method: 'create-key', password: 'text 6' }, expectedFingerprint: 'text 7' },
    { name: 'text 8', destination: 'text 9', signIn: { method: 'config' }, expectedFingerprint: 'text 0' },
  ] satisfies SshHostAddInput[],
  SshHostUpdateInput: [
    { name: 'text 1', destination: 'text 2', expectedFingerprint: 'text 3', signIn: { method: 'create-key', password: 'text 4' } },
    { name: 'text 5', destination: 'text 6' },
  ] satisfies SshHostUpdateInput[],
  SshConfigHost: [
    { alias: 'text 7', hostName: 'text 8', user: 'text 9' },
    { alias: 'text 0', hostName: null, user: null },
  ] satisfies SshConfigHost[],
  SshDirectoryEntry: [
    { name: 'text 1', isGitRepo: true },
    { name: 'text 2', isGitRepo: false },
  ] satisfies SshDirectoryEntry[],
  SshDirectoryListing: [
    { path: 'text 3', insideHome: true, exists: true, entries: [{ name: 'text 4', isGitRepo: true }], truncated: true },
    { path: 'text 5', insideHome: false, exists: false, entries: [], truncated: false },
  ] satisfies SshDirectoryListing[],
  SshRemoteFolderProbe: [
    { exists: true, path: 'text 6', isGitRepo: true },
    { exists: false, path: 'text 7', isGitRepo: false },
  ] satisfies SshRemoteFolderProbe[],
  SshHostCreateInput: [
    { name: 'text 8', destination: 'text 9', key_path: 'text 0', key_created: true },
    { name: 'text 1', destination: 'text 2' },
    { name: 'text 1', destination: 'text 2', key_path: null },
  ] satisfies SshHostCreateInput[],
  SshClearHostDataResult: [
    { foldersLeft: [{ path: 'text 3', reported: true }] },
    { foldersLeft: [] },
  ] satisfies SshClearHostDataResult[],
};

export const values = {
  ValueLocation: Object.keys({ host: true, local: true } satisfies Record<ValueLocation, true>),
  SshHostConnectionState: Object.keys({ connecting: true, connected: true, reconnecting: true, unreachable: true, stopped: true } satisfies Record<SshHostConnectionState, true>),
};
