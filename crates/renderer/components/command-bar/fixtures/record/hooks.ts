/** The hooks behind the rail and a window's header: the ended conversations, the search in them, and a terminal's name. */
import type { Step } from '../../../../hooks/fixtures/record/page';
import { useCommandTerminalHistory } from '../../../../../../src/renderer/components/command-bar/useCommandTerminalHistory';
import { useCommandTerminalRename } from '../../../../../../src/renderer/components/command-bar/useCommandTerminalRename';
import { useEarlierSearch } from '../../../../../../src/renderer/components/command-bar/useEarlierSearch';
import type { CommandTerminalHistoryEntry, CommandTerminalHistorySearchHit, Session } from '../../../../../../src/shared/types';
import { inWorld, terminal, type World } from './scene';

const entry = (id: string, label: string | null, firstPrompt: string | null = null): CommandTerminalHistoryEntry => ({ agentSessionId: id, label, firstPrompt, agentName: 'claude', endedAt: '2026-04-30T00:00:00Z' });
const [LIST, CHANGED, SEARCH, RENAME] = ['sessions.listCommandTerminalHistory', 'sessions.onCommandTerminalHistoryChanged', 'sessions.searchCommandTerminalHistory', 'sessions.renameTransient'];

const playHooks = inWorld({ history: useCommandTerminalHistory, search: useEarlierSearch, rename: useCommandTerminalRename } as never, () => ({}));

const one = entry('a1', 'Fix the login page');
const two = entry('a2', null, 'Why does it loop?');
const three = entry('a3', null, null);
const running = (id: string | null): Session => terminal(1, { agentSessionId: id });
const listed = (...entries: CommandTerminalHistoryEntry[]): Step => ['answer', LIST, entries];
const history = (...steps: Step[]): [World, Step[]] => [{ project: 'p', sessions: [running(null)] }, [['mount', 'history', 'p'], ...steps]];

const hit = (agentSessionId: string, snippet: string, matchStart = 0, matchEnd = 4): CommandTerminalHistorySearchHit => ({ agentSessionId, snippet, matchStart, matchEnd });
const found = (...hits: CommandTerminalHistorySearchHit[]): Step => ['answer', SEARCH, { hits, indexingOff: false }];
const search = (project: string | null, query: string, ...steps: Step[]): [World, Step[]] => [{ project: 'p', sessions: [] }, [['mount', 'search', project, [one, two, three], query], ...steps]];
const typed = (query: string, project = 'p', entries = [one, two, three]): Step => ['update', 'search', project, entries, query];
const WAIT: Step = ['wait', 200];

const named = (label: string | null, byUser = false): World => ({ project: 'p', sessions: [terminal(1, { commandTerminalLabel: label, commandTerminalNamedByUser: byUser } as Partial<Session>)] });
const rename = (world: World, ...steps: Step[]): [World, Step[]] => [world, [['mount', 'rename', 's1', 'slot-1'], ...steps]];
const START: Step = ['use', 'rename', 'startEditing'];
const commit = (value: string, byKey = true): Step => ['use', 'rename', 'commit', value, byKey];

export const hookRecordings = {
  'earlier-conversations': {
    call: playHooks,
    inputs: [
      history(listed(one, two)),
      history(listed()),
      history(['fail', LIST, 'closed'], ['push', CHANGED, 'p'], listed(one)),
      history(listed(one, two), ['push', CHANGED, 'q'], ['push', CHANGED, 'p'], listed(two)),
      // The first read answers after the second.
      history(['push', CHANGED, 'p'], listed(one), listed(two)),
      // A row that was taken away stays away until a read that began later says it is there.
      history(listed(one, two), ['use', 'history', 'hide', 'a1'], ['push', CHANGED, 'p'], listed(one, two)),
      history(listed(one, two), ['push', CHANGED, 'p'], ['use', 'history', 'hide', 'a1'], listed(one, two), ['push', CHANGED, 'p'], listed(one, two)),
      history(['use', 'history', 'hide', 'a1'], listed(one)),
      // A conversation that runs again is not an ended one.
      history(listed(one, two), ['state', { sessions: [running('a1')] }], ['state', { sessions: [running('')] }]),
      history(listed(one), ['update', 'history', 'q'], listed(two), ['update', 'history', null], ['update', 'history', 'p'], listed(three)),
      history(['update', 'history', 'q'], listed(one), listed(two)),
      history(['unmount', 'history'], listed(one), ['push', CHANGED, 'p']),
      [{ project: null }, [['mount', 'history', null], ['push', CHANGED, 'p']]],
    ] as [World, Step[]][],
  },
  'earlier-search': {
    call: playHooks,
    inputs: [
      search('p', ''),
      search('p', '  '),
      search(null, 'login', WAIT),
      search('p', ' login ', WAIT, found(hit('a1', 'login again'), hit('a2', 'the login loop', 4, 9), hit('gone', 'login'))),
      search('p', 'lo', ['wait', 100], typed('loop'), ['wait', 199], ['wait', 1], found(hit('a3', 'a loop'))),
      // The answer for "lo" stays while "LOOP" is typed, and goes for "x".
      search('p', 'lo', WAIT, found(hit('a3', 'a loop')), typed('LOOP'), WAIT, found(hit('a3', 'a LOOP', 2, 6)), typed('x'), typed('')),
      search('p', 'loop', WAIT, typed('login'), found(hit('a3', 'late')), WAIT, found(hit('a3', 'login'))),
      search('p', 'loop', WAIT, ['fail', SEARCH, 'closed']),
      search('p', 'loop', WAIT, ['answer', SEARCH, { hits: [], indexingOff: true }], typed('loops')),
      search('p', 'loop', WAIT, found(hit('a3', 'a loop')), typed('loop', 'q'), WAIT, found(hit('a3', 'q loop'))),
      search('p', 'loop', WAIT, found(hit('a3', 'a loop')), typed('loop', 'p', [one])),
      search('p', 'loop', ['unmount', 'search'], WAIT),
    ] as [World, Step[]][],
  },
  'terminal-rename': {
    call: playHooks,
    inputs: [
      rename(named(null), START, commit('  Release   notes '), ['answer', RENAME, true], ['state', named('Release notes', true)], ['state', named('Other')]),
      rename(named('Old'), START, ['use', 'rename', 'cancel']),
      rename(named('Old'), START, commit('New'), ['answer', RENAME, false]),
      rename(named('Old'), START, commit('New'), ['fail', RENAME, 'the terminal is gone']),
      rename(named('Old'), START, commit('New'), ['fail', RENAME, 'Error: ']),
      // Enter keeps a name the first prompt gave. Leaving the field does not.
      rename(named('Old'), START, commit('Old', false), START, commit('Old', true), ['answer', RENAME, true]),
      rename(named('Old', true), START, commit('Old', true)),
      rename(named('Old', true), START, commit('Command Terminal 1'), ['answer', RENAME, true], ['state', named(null)]),
      rename(named('Old', true), START, commit('')),
      rename(named('Old'), commit('New'), ['state', named('Third')], ['answer', RENAME, true], ['state', named('New')], ['state', named('Fourth')]),
      [named('Old'), [['mount', 'rename', null, 'slot-2'], START, commit('New'), ['update', 'rename', 's1', 'slot-2']]],
      [named(null), [['mount', 'rename', 's9', 'mine']]],
    ] as [World, Step[]][],
  },
};
