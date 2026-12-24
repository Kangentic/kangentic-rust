// In place of the hook that fits a terminal to its pane, which another crate has: it says how it is used.
import { useEffect, useRef } from 'react';
import { play } from './useTerminal';

interface Options { enabled?: boolean; deferContainerResize?: boolean; immediatePanelResize?: boolean; onDeferredResizeSettled?: () => void }

export function useTerminalRefit({ enabled = true, deferContainerResize = false, immediatePanelResize = false, onDeferredResizeSettled }: Options): void {
  const settled = useRef(onDeferredResizeSettled);
  settled.current = onDeferredResizeSettled;
  useEffect(() => {
    play()?.hear('refit', enabled, deferContainerResize, immediatePanelResize);
    const tell = () => settled.current?.();
    play()?.onResizeSettled.add(tell);
    return () => { play()?.onResizeSettled.delete(tell); };
  }, [enabled, deferContainerResize, immediatePanelResize]);
}
