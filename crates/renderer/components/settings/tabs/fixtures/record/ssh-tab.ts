// The SSH tab, with hosts in every state.
import type { SshHost, SshHostStatus } from '../../../../../../../src/shared/types';
import type { TabState } from './state';

export const FOUND = { found: true, version: 'OpenSSH_9.5p1', error: null };
export const host = (id: string, name: string, destination: string, more: Partial<SshHostStatus> = {}, own: Partial<SshHost> = {}): SshHostStatus => ({
  host: { id, name, destination, key_path: null, key_created: false, created_at: '2026-06-01T12:00:00.000Z', removed_at: null, reveal_pending: false, ...own },
  state: 'connected', detail: null, since: '2026-11-01T15:17:00.000Z', projectCount: 0, ...more,
});
export const LAB = host('lab', 'Lab', 'dev@lab.example.com');
export const BUILD = host('build', 'Build server', 'dev@build.example.com', {
  state: 'unreachable', detail: 'ssh: connect to host build.example.com port 22: Connection timed out', projectCount: 2,
});
export const CHANGED = host('changed', 'Rebuilt', 'dev@rebuilt.example.com', {
  state: 'unreachable', detail: '@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @', projectCount: 1,
});
/** These hosts, as the store has them once they were read. */
export const known = (hosts: SshHostStatus[], more: TabState['ssh'] = {}): TabState => ({ ssh: { hosts, hostsLoaded: true, client: FOUND, ...more } });

export const sshTab: [string, TabState][] = [
  // What main has not said yet.
  ['ssh', {}],
  ['ssh', known([])],
  ['ssh', known([], { client: { found: false, version: null, error: 'spawn ssh ENOENT' } })],
  ['ssh', known([], { client: { found: false, version: null, error: null } })],
  ['ssh', known([], { client: { found: true, version: null, error: null } })],
  ['ssh', known([], { hostsError: 'the hosts could not be read' })],
  ['ssh', { ssh: { hosts: [], hostsLoaded: false, hostsError: 'the hosts could not be read' } }],
  ['ssh', known([LAB], { hostsError: 'the hosts could not be read' })],
  ['ssh', known([LAB, BUILD, CHANGED])],
  ['ssh', known((['connecting', 'reconnecting', 'stopped', 'unreachable'] as SshHostStatus['state'][])
    .map((state, at) => host(`host-${at}`, `Host ${at}`, `dev@host-${at}.example.com`, { state, since: '2026-11-02T08:00:00.000Z', projectCount: at })))],
  // Its reason does not show while it is not out of reach.
  ['ssh', known([host('a', 'A', 'a', { state: 'reconnecting', detail: 'REMOTE HOST IDENTIFICATION HAS CHANGED', since: null })])],
  ['ssh', known([host('a', 'A', 'a', { state: 'unreachable', detail: '', since: '' })])],
  ['ssh', known([host('a', 'A', 'a', { state: 'unreachable', detail: 'Remote host identification has changed.' })])],
];
