/**
 * The Command Terminal over the app's own stores. Only the main process is not there: a call to it is a line, and
 * an `answer` step answers it. After each step, `now` says which parts of the stores changed.
 */
import { endings, play, type Scene, type Step } from '../../../../hooks/fixtures/record/page';
import { mount, type Mounted } from '../../../../hooks/fixtures/record/hooks';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import * as closing from '../../../../../../src/renderer/utils/window-closing';
import { commandWindowManager } from '../../../../../../src/renderer/window-manager/store/window-store';
import { change, parts, stores } from './world';
import type { World } from './rows';

export { pair, terminal, type World } from './rows';

const usual = stores.map((store) => store.getState());

type Actions = Record<string, (...values: never[]) => unknown>;
type Hook = (...values: never[]) => unknown;

/** Plays steps in a world. A hook is mounted by its name, and what it gives is a line when it changed. */
export const inWorld = (hooks: Record<string, Hook>, more: (scene: Scene) => Actions) => (start: World, steps: Step[]) => {
  const looks = steps.flatMap((step): Step[] => [step, ['look']]);
  const left = play([['look'], ...looks], (scene) => {
    const { note, push } = scene;
    stores.forEach((store, index) => store.setState(usual[index], true));
    Object.assign(commandWindowManager.sequences ?? {}, { window: 0, tile: 0 });
    resetRendererFailureReports();
    setRendererFailureSink((_error, tags) => note('report', tags.area, tags.op));
    endings.push(() => setRendererFailureSink(null));
    const { windowClosingState } = closing as unknown as { windowClosingState: { closing: boolean } };
    windowClosingState.closing = false;
    endings.push(() => { windowClosingState.closing = false; });
    useToastStore.setState({ addToast: (({ title, message, variant, reported }: Record<string, unknown>) => { note('toast', variant ?? 'info', title, message, reported === true); return 'toast'; }) as never });
    change(start);
    const mounted = new Map<string, Mounted<unknown[], unknown>>();
    const last = new Map<string, string>();
    const say = (name: string, value: unknown) => {
      const text = JSON.stringify(value) ?? 'undefined';
      if (last.get(name) === text) return;
      last.set(name, text);
      // Without what a hook gives to call.
      note(name, JSON.parse(text === 'undefined' ? 'null' : text));
    };
    return {
      state: change,
      push,
      closing: () => { windowClosingState.closing = true; },
      mount: (name: string, ...values: unknown[]) => { mounted.set(name, mount((given: unknown[]) => hooks[name](...(given as never[])), values)); },
      update: (name: string, ...values: unknown[]) => { mounted.get(name)?.update(values); },
      unmount: (name: string) => { mounted.get(name)?.unmount(); mounted.delete(name); },
      /** Calls a function that the hook gave. */
      use: (name: string, action: string, ...values: unknown[]) => { (mounted.get(name)?.result() as Record<string, (...given: unknown[]) => void>)[action](...values); },
      look: () => {
        for (const [name, value] of Object.entries(parts())) say(name, value);
        for (const [name, { result }] of mounted) say(`gives ${name}`, result());
      },
      ...more(scene),
    };
  });
  // The port writes nothing to a console.
  return left.then((moments) => (moments as unknown[][][]).map((lines) => lines.filter(([name]) => name !== 'warning')));
};
