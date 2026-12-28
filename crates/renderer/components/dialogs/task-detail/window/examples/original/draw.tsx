/** In place of the recorder's `draw.tsx`: a scene's component is kept for `main.tsx`, which draws it in the page. */
import type { ReactNode } from 'react';

export interface Drawn<Props> {
  view: (props: Props) => ReactNode;
  steps?: (scene: { note: (...line: unknown[]) => void }) => Record<string, (...values: never[]) => unknown>;
}

let chosen: Drawn<never> | null = null;
export const choice = () => chosen;
export const playDrawn = <Props,>(drawn: Drawn<Props>) => async (): Promise<unknown[]> => {
  chosen = drawn as unknown as Drawn<never>;
  return [];
};
