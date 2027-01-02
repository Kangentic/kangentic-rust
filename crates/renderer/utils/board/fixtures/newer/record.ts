// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import { derivePanelSessionId } from '../../../../../../src/renderer/utils/focused-sessions';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import focus from '../record/focus';
import { each } from '../record/helpers';
import { session } from '../record/samples';

const running = (id: string) => session(id, { taskId: `task-${id}`, projectId: 'p' });
const given = (activeSessionId: string | null, otherBoards: string[], change: object = {}) => ({
  activeSessionId, sessions: ['a', 'b', 'c'].map(running), currentProjectId: 'p', sessionActivity: {}, ...change, otherBoardTaskIds: new Set(otherBoards.map((id) => `task-${id}`)),
});

const target = focus['dictation-target'].call;
type Scene = Parameters<typeof target>[0];
const scene = (activeSessionId: string | null): Scene => ({
  layers: {}, sessions: ['a', 'b', 'c'].map(running), sessionActivity: {}, activeSessionId, commandBarVisible: false, transientSessions: {}, projectId: 'p',
});
const lane = (id: string) => ({ id: `lane-${id}`, board_id: id, position: 0 });
const speak = (given: Scene, otherBoards: string[]) => {
  const tasks = ['a', 'b', 'c'].map((id) => ({ id: `task-${id}`, swimlane_id: otherBoards.includes(id) ? 'lane-bugs' : 'lane-work' }));
  useBoardStore.setState({ openBoardId: 'work', swimlanes: [lane('work'), lane('bugs')] as never, tasks: tasks as never });
  return target(given, null, 'gone', false);
};

export default {
  // With nothing else in front, the words go to the terminal that the panel shows.
  'dictation-target': {
    call: speak,
    inputs: [[scene('a'), []], [scene('a'), ['a']], [scene('a'), ['a', 'b']], [scene('a'), ['a', 'b', 'c']], [scene(null), ['a']]] as [Scene, string[]][],
  },
  'panel-session-id': {
    call: derivePanelSessionId,
    inputs: each([
      given('a', []), given('a', ['b']),
      // The tab that was open belongs to another board.
      given('a', ['a']), given('a', ['a', 'b']), given('a', ['a', 'b', 'c']), given(null, ['a']),
      given('b', ['b'], { sessionActivity: { a: 'thinking', c: 'idle' } }), given('b', ['b', 'c'], { sessionActivity: { a: 'thinking', c: 'idle' } }),
      given('b', ['b'], { ownedSessionIds: new Set(['a']) }), given('__all__', ['a']),
    ]),
  },
};
