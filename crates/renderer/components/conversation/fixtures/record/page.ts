// The page the originals run in: the one that draws, with the main process of the hooks' recordings behind it.
import '../../../../../../scripts/port-record-page';
import { computer, play as playSteps, replaceGlobals, type Scene, type Step } from '../../../../hooks/fixtures/record/page';

export { endings, page, replaceGlobals } from '../../../../hooks/fixtures/record/page';
export { drawn } from '../../../../../../scripts/port-record-page';
export { mount, type Mounted } from '../../../../hooks/fixtures/record/hooks';
export type { Step } from '../../../../hooks/fixtures/record/page';

/** `Date.now()` in each scene, where the player of `ui-hooks` holds it too. */
export const NOW = '2026-10-04T12:00:00.000Z';

const nothing = () => {};
const media = { matches: false, addEventListener: nothing, removeEventListener: nothing };
Object.assign(globalThis, { matchMedia: () => media, devicePixelRatio: 1, innerWidth: 1280, innerHeight: 800 });
const drawingDocument = globalThis.document;
// The title bar reads the system once, as it loads. A recording with a `platform` runs on that one.
computer.platform = process.env.PORT_RECORD_PLATFORM || 'win32';

type Bridge = Record<string, Record<string, (...values: unknown[]) => Promise<unknown>>>;

/** `play` of `ui-hooks`, with `setInterval` and a clipboard, whose writes wait for an answer as a call does. */
export async function play(steps: Step[], begin: (scene: Scene) => Record<string, (...values: never[]) => unknown>): Promise<unknown[]> {
  try {
    return await playSteps(steps, (scene) => {
      const running = new Map<number, number>();
      let nextId = 0;
      replaceGlobals({
        setInterval: (run: () => void, delay: number) => {
          nextId += 1;
          const id = nextId;
          const again = () => {
            running.set(id, setTimeout(again, delay) as unknown as number);
            run();
          };
          running.set(id, setTimeout(again, delay) as unknown as number);
          return id;
        },
        clearInterval: (id: number) => {
          clearTimeout(running.get(id));
          running.delete(id);
        },
        navigator: { clipboard: { writeText: (text: string) => (globalThis as unknown as { electronAPI: Bridge }).electronAPI.clipboard.writeText(text) } },
      });
      return begin(scene);
    });
  } finally {
    Object.assign(globalThis, { document: drawingDocument });
  }
}
