// The dialog that adds a project.
import { drawn } from '../../../../../../../scripts/port-record-page';
import { createElement } from 'react';
import type { ReactElement } from 'react';
import { AddProjectDialogs } from '../../../../../../../src/renderer/components/dialogs/AddProjectDialogs';
import { useSshStore } from '../../../../../../../src/renderer/stores/ssh-store';
import type { SshDirectoryListing, SshHostConnectionState, SshHostStatus } from '../../../../../../../src/shared/types';
import { opened } from './menus';
import { pieces } from './pieces';

const host = (id: string, name: string, state: SshHostConnectionState): SshHostStatus => ({
  host: { id, name, destination: id, key_path: null, key_created: false, created_at: '', removed_at: null, reveal_pending: false }, state, detail: null, since: null, projectCount: 0,
});

export const addProjectChoice = (hosts: SshHostStatus[], isOpen: boolean) => {
  useSshStore.setState({ hosts, addProjectDialog: isOpen ? { kind: 'chooser' } : { kind: 'closed' } });
  return pieces(drawn(createElement(AddProjectDialogs)));
};

interface Folders { listing?: SshDirectoryListing; listedFor?: string; error?: string; loading?: boolean; home?: string }
interface Draft {
  folder?: string; name?: string; busy?: boolean; error?: string; suggestions?: Folders; wantsSuggestions?: boolean; highlight?: number; browser?: Folders; browsing?: boolean;
}
const statesOf = (folders: Folders = {}) => [folders.listing ?? null, folders.listedFor ?? null, folders.error ?? null, folders.loading ?? false, folders.home ?? null];

/** The form, whose component is not exported: the element the dialogs give is drawn with its first states filled in. */
export const remoteProject = (state: SshHostConnectionState | null, draft: Draft) => {
  useSshStore.setState({ hosts: state ? [host('h', 'Build "box"', state)] : [], addProjectDialog: { kind: 'remote', hostId: 'h' } });
  const states = [
    draft.folder ?? '', draft.name ?? null, draft.busy ?? false, draft.error ?? null, ...statesOf(draft.suggestions), draft.wantsSuggestions ?? false,
    draft.highlight ?? -1, { vertical: 'below', horizontal: 'right' }, ...statesOf(draft.browser), draft.browsing ?? false,
  ];
  const form = () => {
    const element = AddProjectDialogs() as ReactElement;
    return (element.type as (props: unknown) => ReactElement)(element.props);
  };
  return pieces(opened(form, states, {}));
};

export const choiceInputs: Parameters<typeof addProjectChoice>[] = [
  [[], false],
  [[], true],
  [(['connected', 'connecting', 'reconnecting', 'unreachable', 'stopped'] as const).map((state, index) => host(`h${index}`, `Host <${index}>`, state)), true],
];

const names = ['api', 'app', 'Apple', 'docs', 'e', 'f', 'g', 'h', 'i', 'j'];
const listing = (path: string, more: Partial<SshDirectoryListing> = {}): SshDirectoryListing => ({
  path, insideHome: true, exists: true, truncated: false, entries: names.map((name, index) => ({ name, isGitRepo: index % 2 === 0 })), ...more,
});
const home = '/home/dev';
const code = { listing: listing('/home/dev/code'), listedFor: '~/code/', home };
const browsing = (browser: Folders, more: Draft = {}): Parameters<typeof remoteProject> => ['connected', { browsing: true, suggestions: { home }, browser, ...more }];
export const remoteInputs: Parameters<typeof remoteProject>[] = [
  ['connecting', {}],
  [null, {}],
  ['connected', { suggestions: { home } }],
  ['connected', { folder: '~/code/my api/', suggestions: { home } }],
  ['connected', { folder: ' /~/ ' }],
  ['connected', { folder: '~/code', name: '' }],
  ['connected', { folder: '~/code', name: '  ' }],
  ['connected', { folder: '~/code', name: 'Mine <1>', busy: true }],
  ['stopped', { folder: '~/gone', error: 'the host said "no" <again>' }],
  ['unreachable', { folder: '~/code', suggestions: { error: 'ssh: could not connect', listedFor: '~/' } }],
  ['connected', { folder: '~/code/', suggestions: code, wantsSuggestions: true }],
  ['connected', { folder: '~/code/AP', suggestions: code, wantsSuggestions: true }],
  ['connected', { folder: '~/code/AP', suggestions: code, wantsSuggestions: true, highlight: 1 }],
  ['connected', { folder: '~/code/AP', suggestions: code }],
  ['connected', { folder: '~/code/zzz', suggestions: code, wantsSuggestions: true }],
  ['connected', { folder: '~/other/', suggestions: code, wantsSuggestions: true }],
  ['connected', { folder: '~/code/', suggestions: { ...code, listing: listing('/home/dev/code', { exists: false }) }, wantsSuggestions: true }],
  browsing({ loading: true }),
  browsing({ listing: listing('/home/dev/code/deep'), listedFor: '/home/dev/code/deep' }),
  browsing({ listing: listing(home, { truncated: true }), loading: true }),
  browsing({ listing: listing('/srv', { insideHome: false }) }),
  browsing({ listing: listing('/home/dev/gone', { exists: false, entries: [] }) }),
  browsing({ listing: listing('/home/dev/empty', { entries: [] }) }),
  browsing({ error: 'permission denied' }),
  browsing({ listing: listing(home) }, { suggestions: {} }),
];
