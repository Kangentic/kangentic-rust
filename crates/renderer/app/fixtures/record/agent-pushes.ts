/** The lists an agent's changes load again. */
import { play, type Step } from '../../../hooks/fixtures/record/page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import { project, reset } from '../../../hooks/fixtures/record/panels';
import * as coalescer from '../../../../../src/renderer/lib/session-update-coalescer';
import * as projectCache from '../../../../../src/renderer/stores/project-cache';
import { useAgentDrivenInvalidation } from '../../../../../src/renderer/hooks/useAgentDrivenInvalidation';
import { useBacklogStore } from '../../../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';

const setProject = (id: string | null): void => useProjectStore.setState({ currentProject: id === null ? null : project(id) });

const playPushes = (open: string | null, steps: Step[]) => play(steps, ({ note, push }) => {
  reset();
  coalescer.resetCoalescerForHmr();
  setProject(open);
  useBoardStore.setState({ loadBoard: () => note('board') } as never);
  useBacklogStore.setState({ loadBacklog: () => note('backlog') } as never);
  useConfigStore.setState({ loadConfig: () => note('config') } as never);
  let waits: string | null = null;
  let click: (() => void) | undefined;
  useSessionStore.setState({
    requestHideCommandBar: () => undefined,
    setDetailTaskId: (id: string) => note('opens', useProjectStore.getState().currentProject?.id, id),
    setPendingOpenTaskId: (id: string | null) => { waits = id; },
  } as never);
  useProjectStore.setState({ openProject: (id: string) => { note('opens', id, waits); return Promise.resolve('opened'); } } as never);
  useToastStore.setState({
    addToast: (({ onOpen, ...toast }: { onOpen?: () => void }) => {
      note('toast', toast);
      click = onOpen;
      onOpen?.();
      return 'toast';
    }) as never,
  });
  projectCache.seenProjects.clear();
  for (const id of ['a', 'b', 'c']) projectCache.markProjectSeen(id);
  const mounted = mount(useAgentDrivenInvalidation, undefined);
  return {
    push,
    /** A click on the last toast, some time after it came. */
    click: () => click?.(),
    project: setProject,
    begin: coalescer.beginBoardDrag,
    end: coalescer.endBoardDrag,
    stale: () => note('out of date', [...projectCache.dirtyProjects].sort()),
    unmount: () => mounted.unmount(),
  };
});
const pushed: Array<[string, ...unknown[]]> = [
  ['tasks.onCreatedByAgent', 'task-1', 'Fix login', 'To Do'], ['tasks.onUpdatedByAgent', 'task-1', 'Fix login'], ['tasks.onDeletedByAgent', 'task-1', 'Fix login'], ['tasks.onSessionResync'],
  ['tasks.onPrLinkChanged'], ['tasks.onMovedByMobile'], ['tasks.onMovedByAutomation'], ['tasks.onChangedInOtherWindow'], ['swimlanes.onUpdatedByAgent', 'lane-1', 'Review'], ['backlog.onChangedByAgent'],
];

export default {
  'agent-pushes': {
    call: playPushes,
    inputs: [
      ...pushed.flatMap((push) => [['a', 'a'], ['a', 'b'], ['a', ''], ['a', undefined], [null, 'b'], [null, undefined]].map(([open, target]) => [open, [
        ['push', ...push, ...(target === undefined ? [] : [target])], ['wait', 249], ['wait', 1], ['stale'],
      ]])),
      ['a', [['push', 'backlog.onLabelColorsChanged'], ['stale'], ['wait', 250]]],
      ['a', [['push', ...pushed[0], 'a'], ['wait', 200], ['push', ...pushed[0], 'a'], ['wait', 200], ['push', ...pushed[1], 'a'], ['wait', 50], ['wait', 200]]],
      ['a', [['push', ...pushed[0], 'a'], ['wait', 100], ['project', 'b'], ['wait', 150], ['push', ...pushed[1], 'a'], ['stale']]],
      ['a', [['begin'], ['push', ...pushed[0], 'a'], ['push', 'backlog.onLabelColorsChanged'], ['wait', 250], ['end']]],
      // It goes while a drag holds its reload back.
      ['a', [['begin'], ['push', ...pushed[0], 'a'], ['wait', 250], ['unmount'], ['end']]],
      // A toast opens its task in the project that was open when it came.
      ...[[], ['a'], ['']].map((target) => ['a', [['push', ...pushed[0], ...target], ['project', 'b'], ['click']]]),
      [null, [['push', ...pushed[1]], ['project', 'b'], ['click']]],
      ['a', [['push', ...pushed[0], 'a'], ['unmount'], ['wait', 250], ['push', ...pushed[0], 'a'], ['push', 'backlog.onLabelColorsChanged'], ['stale']]],
    ],
  },
};
