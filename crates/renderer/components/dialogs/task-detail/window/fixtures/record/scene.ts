/**
 * Plays a hook of a task's window. `play` and `mount` of `ui-hooks` run it with no page and no component.
 *
 * Every scene knows these steps besides those of `play`: `['draw', props]` draws the hook, `['gone']` takes it
 * away, `['read']` writes down what it gives now, `['do', name, ...values]` calls one of its functions, and
 * `['host', change]` gives the window's host other values.
 */
import { play, replaceGlobals, type Scene, type Step } from '../../../../../../hooks/fixtures/record/page';
import { mount, type Mounted } from '../../../../../../hooks/fixtures/record/hooks';
import { TaskDetailHostProvider, type TaskDetailHostValue } from '../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useProjectStore } from '../../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../../../src/renderer/stores/toast-store';

export interface Played<Props, Result> {
  hook: (props: Props) => Result;
  /** What a `read` writes down. */
  view: (result: Result) => unknown;
  /** What a `do` can call. */
  acts?: (result: () => Result, scene: Scene) => Record<string, (...values: never[]) => unknown>;
  /** Steps that only this hook knows. */
  steps?: (scene: Scene) => Record<string, (...values: never[]) => unknown>;
  /** What the host of the window is before a step changes it. */
  host?: (scene: Scene) => object;
  /** What a change of the host in a step stands for. */
  change?: (change: object) => object;
}

export const HOST = {
  projectId: 'p1', projectPath: '/mock/project', defaultAgent: null, swimlanes: [], shortcuts: [],
  config: { labelColors: {}, defaultBaseBranch: 'main', worktreesEnabled: true, agentExecution: {}, browserEnabled: true },
  shortcutsSuppressed: false, canOpenConversation: true,
};

/** `useContext` of `mount` reads the value where React keeps it. */
function provide(value: object): void {
  const { type } = TaskDetailHostProvider({ value: value as TaskDetailHostValue, children: null }) as unknown as { type: { _currentValue: unknown } };
  type._currentValue = value;
}

export const toasts = () => useToastStore.getState().toasts.map(({ title, message, variant, reported }) => ({ title, message, variant, reported: reported === true }));

export function playHook<Props, Result>({ hook, view, acts, steps, host: gives, change: reads = (change) => change }: Played<Props, Result>): (played: Step[]) => Promise<unknown[]> {
  return (played) => play(played, (scene) => {
    const { note } = scene;
    let host: object = { ...(gives?.(scene) ?? HOST), updateAttachmentCount: (taskId: string, delta: number) => note('count', taskId, delta) };
    let drawn: Mounted<Props, Result> | null = null;
    const result = (): Result => {
      if (!drawn) throw new Error('nothing is drawn');
      return drawn.result();
    };
    const { error } = console;
    console.error = () => note('error');
    replaceGlobals({
      navigator: { clipboard: { writeText: (text: string) => { note('copied', text); return Promise.resolve(); } } },
      dispatchEvent: (event: Event) => { note('sent', event.type); return true; },
    });
    provide(host);
    useProjectStore.setState({ currentProject: { id: 'p1', path: '/mock/project' } } as never);
    useToastStore.setState({ toasts: [] });
    useSessionStore.setState({ sessions: [], _sessionByTaskId: new Map(), sessionActivity: {}, sessionUsage: {}, spawnProgress: {}, dialogSessionIds: [] } as never);
    const called = acts?.(result, scene) ?? {};
    return {
      draw: (props: Props) => { if (drawn) drawn.update(props); else drawn = mount(hook, props); },
      gone: () => { drawn?.unmount(); console.error = error; },
      read: () => note(view(result())),
      host: (change: object) => { host = { ...host, ...reads(change) }; provide(host); },
      do: (name: string, ...values: never[]) => { void called[name](...values); },
      ...steps?.(scene),
    };
  });
}
