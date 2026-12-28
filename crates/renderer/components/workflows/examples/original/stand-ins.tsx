/**
 * What stands in the page of the original for the parts that other crates port: the terminal with what is around it,
 * and a task's window. `../pages/others.rs` draws the same. TypeScript, because the original is.
 */
import { useCallback, useEffect, useRef, useState, type PointerEvent, type RefObject } from 'react';
import { registerWindowCloser, unregisterWindowCloser } from '../../../../../../src/renderer/window-manager/store/window-close-registry';
import { registerTerminalFind, setTerminalFindOpen } from '../../../../../../src/renderer/utils/terminal-find-registry';

let tell: (name: string, ...given: unknown[]) => void = () => {};
/** What the stand-ins are asked goes there. */
export const listen = (listener: typeof tell) => { tell = listener; };

type Agent = { name: string } | undefined;
interface TerminalOptions {
  sessionId: string; fontFamily: string; fontSize: number; lineHeight?: number; cursorStyle: string; colors?: object; shellName?: string; pasteImageCapability?: Agent;
}

/** Its screen is a box with what the terminal was built with. */
export function useTerminal({ sessionId, fontFamily, fontSize, lineHeight, cursorStyle, colors, shellName, pasteImageCapability }: TerminalOptions) {
  const terminalRef = useRef<HTMLDivElement>(null);
  const given = JSON.stringify([sessionId, fontFamily, fontSize, lineHeight ?? null, cursorStyle, colors ?? {}, shellName ?? null, pasteImageCapability?.name ?? null]);
  const initTerminal = useCallback(() => {
    tell('terminal', 'init');
    const screen = document.createElement('div');
    screen.tabIndex = 0;
    screen.setAttribute('data-testid', 'stand-in-terminal');
    screen.textContent = given;
    terminalRef.current?.replaceChildren(screen);
  }, [given]);
  const [does] = useState(() => ({
    fit: () => tell('terminal', 'fit'),
    flushResize: () => tell('terminal', 'flush'),
    focus: () => {
      tell('terminal', 'focus');
      terminalRef.current?.querySelector<HTMLElement>('div')?.focus();
    },
    paste: (text: string) => {
      tell('terminal', 'paste', text);
      return true;
    },
    find: {},
  }));
  return { terminalRef, initTerminal, ...does };
}

export function useTerminalRefit({ terminalRef, immediatePanelResize }: { terminalRef: RefObject<HTMLElement | null>; immediatePanelResize?: boolean }) {
  useEffect(() => { tell('refit', terminalRef.current !== null, immediatePanelResize === true); }, [terminalRef, immediatePanelResize]);
}

export const mayTakeArrivalFocus = (sessionId: string, site: string, element: HTMLElement | null) => {
  tell('may-focus', sessionId, site, element !== null);
  return true;
};

export const useTerminalFileDrop = (sessionId: string, focus: () => void, paste: (text: string) => boolean, shellName?: string, agent?: Agent) => ({
  given: JSON.stringify([sessionId, shellName ?? null, agent?.name ?? null]),
  onDropped: () => {
    paste('dropped');
    focus();
  },
});

export const FileDropOverlay = ({ given, onDropped }: { given: string; onDropped: () => void }) => (
  <div data-testid="stand-in-drop" data-given={given} style={{ position: 'absolute', bottom: '0px', right: '0px' }} onClick={onDropped}>Drop</div>
);

export function TerminalFindBar({ sessionId }: { sessionId: string }) {
  const [isOpen, setIsOpen] = useState(false);
  useEffect(() => registerTerminalFind(sessionId, () => setIsOpen((open) => !open)), [sessionId]);
  useEffect(() => setTerminalFindOpen(sessionId, isOpen), [sessionId, isOpen]);
  return isOpen ? <div data-testid="stand-in-find" style={{ position: 'absolute', top: '0px', right: '0px' }}>Find</div> : null;
}

interface Detail { windowId: string; anchor: string; title: string; isFocused: boolean; isMaximized: boolean; initialEdit?: boolean; titleBarPointerDown: (event: PointerEvent) => void; requestClose: () => void }

export function MonitorDetailContent({ windowId, anchor, title, isFocused, isMaximized, initialEdit, titleBarPointerDown, requestClose }: Detail) {
  useEffect(() => {
    registerWindowCloser(windowId, requestClose);
    return () => unregisterWindowCloser(windowId);
  }, [windowId, requestClose]);
  return (
    <div data-testid="stand-in-detail" data-given={JSON.stringify([anchor, title, isFocused, isMaximized, initialEdit === true])}>
      <div data-testid="stand-in-title-bar" onPointerDown={titleBarPointerDown}>Title</div>
      <button type="button" data-testid="stand-in-close" onClick={requestClose}>Close</button>
    </div>
  );
}
