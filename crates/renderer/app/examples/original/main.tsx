/**
 * The original's hooks, on the stage that `scripts/port-walk.ts` plays on. `../pages/stage.rs` is the port's.
 * TypeScript, because the original is. `node scripts/port-walk-serve.mjs <port>` serves it at
 * `/crates/renderer/app/examples/original/index.html`, and `?theme=light` shows another theme.
 */
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { createPortal, flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../src/renderer/index.css';
import { OverlayPopover } from '../../../../../src/renderer/components/OverlayPopover';
import { useDeferredTerminalInit } from '../../../../../src/renderer/hooks/useDeferredTerminalInit';
import { usePopoverPosition } from '../../../../../src/renderer/hooks/usePopoverPosition';
import { usePortaledMenuDismiss } from '../../../../../src/renderer/hooks/usePortaledMenuDismiss';
import { useProjectRelocation } from '../../../../../src/renderer/hooks/useProjectRelocation';
import { useSearchPalette } from '../../../../../src/renderer/hooks/useSearchPalette';
import { useSidebarResize } from '../../../../../src/renderer/hooks/useSidebarResize';
import { useSuggestionMenu } from '../../../../../src/renderer/hooks/useSuggestionMenu';
import { useTaskSplitResize } from '../../../../../src/renderer/hooks/useTaskSplitResize';
import { resolveTerminalBackground, useTerminal } from '../../../../../src/renderer/hooks/useTerminal';
import { useTerminalFileDrop } from '../../../../../src/renderer/hooks/useTerminalFileDrop';
import { useTerminalRefit } from '../../../../../src/renderer/hooks/useTerminalRefit';
import { activateLocale } from '../../../../../src/renderer/i18n';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../src/renderer/utils/renderer-failure';
import { captureTerminalScrollback } from '../../../../../src/renderer/utils/terminal-capture-registry';
import { readTerminalGrids } from '../../../../../src/renderer/utils/terminal-grid-registry';
import type { Answers, Stage, State, Walk } from '../../../../../scripts/port-walk';

/** The time in both pages. */
const NOW = Date.parse('2026-11-02T09:05:00.000Z');
Date.now = () => NOW;

type Listener = (...values: unknown[]) => void;
let heard: unknown[] = [];
let answers: Answers = {};
let act: (name: string, value: never) => void = () => {};
const listeners = new Map<string, Set<Listener>>();
const tell = (name: string, value: unknown = null) => { heard.push(['told', [name, value]]); };
const push = (name: string, values: unknown[]) => { for (const hear of [...(listeners.get(name) ?? [])]) hear(...values); };

/** These ask nothing, so they wait for no answer. */
const SAYS_NOTHING = new Set(['sessions.write', 'sessions.ackData', 'sessions.setMounted']);

/** Main says only what a walk makes it say, and what it is asked is written down. */
function holdMain() {
  const api = window.electronAPI as unknown as Record<string, Record<string, unknown>>;
  for (const area of ['analytics', 'clipboard', 'config', 'dialog', 'projects', 'sessions', 'shell', 'tasks']) {
    for (const [method, does] of Object.entries(api[area] ?? {})) {
      if (typeof does !== 'function') continue;
      const name = `${area}.${method}`;
      if (method.startsWith('on')) {
        api[area][method] = (hear: Listener) => {
          const all = listeners.get(name) ?? new Set();
          listeners.set(name, all.add(hear));
          return () => all.delete(hear);
        };
        continue;
      }
      api[area][method] = (...given: unknown[]) => {
        while (given.length > 0 && (given.at(-1) === undefined || given.at(-1) === null)) given.pop();
        heard.push([name, given]);
        if (SAYS_NOTHING.has(name)) return undefined;
        const answer = answers[name];
        if (!answer) return new Promise(() => {});
        const says = () => ('error' in answer ? Promise.reject(new Error(answer.error)) : Promise.resolve(structuredClone(answer.ok)));
        return answer.after ? new Promise((resolve) => { setTimeout(resolve, answer.after); }).then(says) : says();
      };
    }
  }
  api.webUtils.getPathForFile = (file: File) => `C:\\files\\${file.name}`;
}

interface Fired { kind: 'KeyboardEvent' | 'MouseEvent' | 'DragEvent' | 'Event'; type: string; on?: string; init?: Record<string, unknown>; file?: string }

function fire({ kind, type, on, init = {}, file }: Fired) {
  const given = { ...init };
  if (file) {
    const carried = new DataTransfer();
    carried.items.add(new File(['text'], file));
    given.dataTransfer = carried;
  }
  const Kind = window[kind] as unknown as new (type: string, init: object) => Event;
  (on ? document.querySelector(on) : window)?.dispatchEvent(new Kind(type, given));
}

function fill(state: State) {
  if ('tasks' in state) useBoardStore.setState({ tasks: state.tasks as never });
  for (const name of ['sessions', 'sessionActivity', 'dividerRatio']) {
    if (name in state) useSessionStore.setState({ [name]: state[name] } as never);
  }
  if ('settingsOpen' in state) useConfigStore.setState({ settingsOpen: state.settingsOpen as boolean });
  useConfigStore.setState(({ config }) => {
    const next = { ...config };
    for (const name of ['sidebar', 'sidebarVisible', 'terminal']) if (name in state) (next as Record<string, unknown>)[name] = state[name];
    return { config: next, globalConfig: next };
  });
  if (state.push) push(...(state.push as [string, unknown[]]));
  for (const print of (state.prints as [string, string][] | undefined) ?? []) push('sessions.onData', print);
  if (state.act) act(...(state.act as [string, never]));
  if (state.fire) fire(state.fire as Fired);
}

function startOver() {
  for (const store of [useBoardStore, useConfigStore, useProjectStore, useSessionStore, useToastStore]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
  resetRendererFailureReports();
}

const MENU = 'fixed min-w-[170px] bg-surface-raised border border-edge-input rounded-md shadow-xl z-[2147483646] py-1';
const FLYOUT = 'absolute min-w-[150px] bg-surface-raised border border-edge-input rounded-md shadow-xl z-50 py-1';

type Props = Record<string, unknown>;
const DRAWS: Record<string, (given: { props: Props }) => ReactNode> = {
  menu: function Shown() {
    const [open, setOpen] = useState(false);
    const triggerRef = useRef<HTMLButtonElement>(null);
    const menuRef = useRef<HTMLDivElement>(null);
    usePortaledMenuDismiss(open, () => { tell('close'); setOpen(false); }, triggerRef, menuRef);
    const { style } = usePopoverPosition(triggerRef, menuRef, open, { mode: 'dropdown', strategy: 'fixed' });
    return (
      <>
        <button ref={triggerRef} type="button" data-testid="trigger" onClick={() => setOpen(!open)}>
          <span data-testid="inside-trigger">Menu</span>
        </button>
        <input type="text" data-testid="outside" />
        <div data-testid="around" onKeyDown={(event) => tell('key', event.key)}>
          <OverlayPopover open={open} popoverRef={menuRef} style={style} portal className={MENU} data-testid="menu">
            <button type="button" data-testid="row" onClick={() => tell('row')}>Rename</button>
          </OverlayPopover>
        </div>
      </>
    );
  },
  popover: function Shown({ props }) {
    const [open, setOpen] = useState(false);
    const triggerRef = useRef<HTMLButtonElement>(null);
    const popoverRef = useRef<HTMLDivElement>(null);
    const { at, size, triggerWidth, ...options } = props as unknown as { at: [number, number]; size: [number, number]; triggerWidth?: number } & Parameters<typeof usePopoverPosition>[3];
    const { style, placement } = usePopoverPosition(triggerRef, popoverRef, open, options);
    const isFixed = options.strategy === 'fixed' && options.mode === 'dropdown';
    return (
      <div style={{ position: 'fixed', left: `${at[0]}px`, top: `${at[1]}px` }}>
        <button ref={triggerRef} type="button" data-testid="trigger" style={{ width: `${triggerWidth ?? 120}px` }} onClick={() => setOpen(!open)}>Open</button>
        <OverlayPopover open={open} popoverRef={popoverRef} style={style} portal={isFixed} className={isFixed ? MENU : FLYOUT} data-testid="popover">
          <div style={{ width: `${size[0]}px`, height: `${size[1]}px` }}>{`${placement.vertical} ${placement.horizontal}`}</div>
        </OverlayPopover>
      </div>
    );
  },
  suggestions: function Shown({ props }) {
    const items = props.items as string[];
    const [open, setOpen] = useState(false);
    const [text, setText] = useState('');
    const anchorRef = useRef<HTMLInputElement>(null);
    const { highlight, setHighlight, popoverRef, style, placement, handleMenuKey } = useSuggestionMenu({
      anchorRef,
      itemCount: items.length,
      open,
      onChoose: (index) => { tell('choose', index); setText(items[index]); setOpen(false); },
      onDismiss: () => { tell('dismiss'); setOpen(false); },
      onReopen: () => { tell('reopen'); setOpen(true); },
    });
    return (
      <>
        <div onKeyDown={(event) => tell('key', event.key)}>
          <input
            ref={anchorRef}
            type="text"
            data-testid="field"
            value={text}
            onChange={(event) => { setText(event.target.value); setOpen(true); }}
            onKeyDown={(event) => { if (!handleMenuKey(event)) tell('form'); }}
          />
        </div>
        <OverlayPopover
          open={open}
          popoverRef={popoverRef}
          style={style}
          portal
          transformOrigin={placement.vertical === 'above' ? 'bottom center' : 'top center'}
          className={MENU}
          data-testid="suggestions"
        >
          {items.map((item, index) => (
            <button key={item} type="button" role="option" aria-selected={highlight === index} onMouseEnter={() => setHighlight(index)}>{item}</button>
          ))}
        </OverlayPopover>
      </>
    );
  },
  sidebar: function Shown() {
    const config = useConfigStore((state) => state.config);
    const { open, width, isResizing, ready, toggle, onResizeStart } = useSidebarResize(config);
    return (
      <>
        <div data-testid="sidebar" style={{ width: open ? `${width}px` : '0px', height: '80px' }}>
          {open ? 'open' : 'closed'}{isResizing && ' resizing'}{ready && ' ready'}
        </div>
        <div data-testid="divider" style={{ width: '8px', height: '40px' }} onMouseDown={onResizeStart} />
        <button type="button" data-testid="toggle" onClick={toggle}>Toggle</button>
      </>
    );
  },
  split: function Shown() {
    const containerRef = useRef<HTMLDivElement>(null);
    const { ratio, isResizing, onResizeStart } = useTaskSplitResize('task', containerRef);
    return (
      <div ref={containerRef} data-testid="container" style={{ height: '60px' }}>
        <div data-testid="pane" style={{ width: `${ratio * 100}%`, height: '20px' }}>{isResizing && 'resizing'}</div>
        <div data-testid="divider" style={{ width: '8px', height: '20px' }} onMouseDown={onResizeStart} />
      </div>
    );
  },
  palette: function Shown({ props }) {
    const claims = props.claims as boolean | undefined;
    const { isOpen, open, close } = useSearchPalette({ onPlainFindKey: claims === undefined ? undefined : () => { tell('plain-find'); return claims; } });
    return (
      <>
        <input type="text" data-testid="field" />
        <textarea data-testid="area" />
        <select data-testid="select"><option value="a">A</option></select>
        <div data-testid="editable" contentEditable tabIndex={0} suppressContentEditableWarning>Text</div>
        <button type="button" data-testid="button" onClick={open}>Find</button>
        {isOpen && <div data-testid="palette"><button type="button" data-testid="close" onClick={close}>Close</button></div>}
      </>
    );
  },
  relocate: function Shown({ props }) {
    const onRelocated = useCallback((project: { path: string }) => tell('relocated', project.path), []);
    const { requestMove, relocationDialog } = useProjectRelocation(onRelocated);
    return (
      <>
        <button type="button" data-testid="move" onClick={() => void requestMove(props.project as never)}>Move...</button>
        {relocationDialog}
      </>
    );
  },
  drop: function Shown({ props }) {
    const focus = useCallback(() => tell('focus'), []);
    const paste = useCallback((text: string) => { tell('paste', text); return (props.takes as boolean | undefined) ?? true; }, [props]);
    const drop = useTerminalFileDrop(props.sessionId as string, focus, paste, props.shellName as string | undefined, props.capability as never);
    return (
      <div
        data-testid="overlay"
        style={{ height: '60px' }}
        onDragEnter={drop.handleOverlayDragEnter}
        onDragLeave={drop.handleOverlayDragLeave}
        onDragOver={drop.handleOverlayDragOver}
        onDrop={drop.handleOverlayDrop}
      >
        {drop.fileDragActive && 'active'}{drop.hoveringOverlay && ' hovering'}
      </div>
    );
  },
  terminal: ShownTerminal,
};

/** A pane with a terminal, as `TerminalTab` has one, without what stands over it. */
function ShownTerminal({ props }: { props: Props }) {
  const sessionId = (props.sessionId as string | undefined) ?? null;
  const mayFocus = (props.mayFocus as boolean | undefined) ?? true;
  const settings = useConfigStore((state) => state.config.terminal);
  const [isSettled, setIsSettled] = useState(false);
  const [size, setSize] = useState(props.size as [number, number]);
  const { terminalRef, initTerminal, fit, flushResize, focus, paste, reloadScrollback, scrollbackPending, suppressDataRef, find } = useTerminal({
    sessionId,
    fontFamily: settings.fontFamily,
    fontSize: settings.fontSize,
    lineHeight: settings.lineHeight,
    cursorStyle: settings.cursorStyle,
    colors: settings.colors,
    shellName: props.shellName as string | undefined,
    releaseEscapeWhenPointerOutside: props.releaseEscape as boolean | undefined,
    pasteImageCapability: props.capability as never,
    onScrollbackSettled: useCallback(() => { tell('settled'); setIsSettled(true); }, []),
    mayTakeArrivalFocus: useCallback((site: string) => { tell('arrival', site); return mayFocus; }, [mayFocus]),
    linkBrowser: null,
  });
  const { initializedRef } = useDeferredTerminalInit({ terminalRef, initTerminal });

  useEffect(() => {
    const frame = requestAnimationFrame(() => {
      if (initializedRef.current && !scrollbackPending.current) fit();
      if (initializedRef.current) {
        tell('arrival', 'tab-init');
        if (mayFocus) focus();
      }
    });
    const late = setTimeout(() => { if (initializedRef.current && !scrollbackPending.current) fit(); }, 100);
    return () => { cancelAnimationFrame(frame); clearTimeout(late); };
  }, [fit, focus, initializedRef, mayFocus, scrollbackPending]);

  useTerminalRefit({
    terminalRef,
    initializedRef,
    fit,
    flushResize,
    enabled: true,
    deferContainerResize: props.defersResize as boolean | undefined,
    immediatePanelResize: props.immediateResize as boolean | undefined,
    onDeferredResizeSettled: useCallback(() => reloadScrollback({ skipResize: true }), [reloadScrollback]),
  });
  useEffect(() => find.onResults(({ resultIndex, resultCount }) => tell('results', [resultIndex, resultCount])), [find]);

  const acts: Record<string, (value: never) => void> = {
    read: () => {
      const shown = captureTerminalScrollback(sessionId);
      const grid = readTerminalGrids().at(0);
      tell('screen', {
        grid: grid ? [grid.cols, grid.rows] : null,
        lines: shown?.visibleLines ?? null,
        atBottom: shown?.atBottom ?? null,
        hasKeyboard: !!document.activeElement?.closest('.xterm'),
        isPending: scrollbackPending.current,
      });
    },
    size: (next) => flushSync(() => setSize(next)),
    fit,
    focus,
    paste: (text) => tell('pasted', paste(text)),
    reload: () => reloadScrollback(),
    suppress: (isSuppressed) => { suppressDataRef.current = isSuppressed; },
    older: (query) => find.find(query, 'older'),
    newer: (query) => find.find(query, 'newer'),
    clear: () => find.clear(),
    reach: () => { const { alternate, lines } = find.readReach(); tell('reach', [alternate, lines]); },
    history: (opens) => { if (opens) void find.openHistory().then((isOpen) => tell('history', isOpen)); else find.closeHistory(); },
  };
  act = (name, value) => acts[name](value);

  const background = resolveTerminalBackground(settings.colors);
  return (
    <>
      <div data-testid="veil">{isSettled ? 'settled' : 'veiled'}</div>
      <input type="text" data-testid="beside" />
      {createPortal(
        <div
          data-terminal-host
          className="h-full w-full relative"
          style={{ position: 'fixed', left: '24px', top: '120px', width: `${size[0]}px`, height: `${size[1]}px`, backgroundColor: background }}
        >
          <div ref={terminalRef} className="h-full w-full" />
        </div>,
        document.body,
      )}
    </>
  );
}

function Walked() {
  const [shown, setShown] = useState<{ walk: Walk | null; turn: number }>({ walk: null, turn: 0 });
  const stage: Stage = {
    show: (text) => {
      const walk = JSON.parse(text) as Walk | null;
      flushSync(() => setShown(({ turn }) => ({ walk: null, turn })));
      startOver();
      heard = [];
      answers = walk?.answers ?? {};
      fill(walk?.state ?? {});
      flushSync(() => setShown(({ turn }) => ({ walk, turn: turn + 1 })));
    },
    set: (state) => flushSync(() => fill(JSON.parse(state) as State)),
    answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as Answers) }; },
    heard: () => {
      const toasts = useToastStore.getState().toasts.map((toast) => [toast.variant, toast.title, toast.message]);
      return JSON.stringify({ asked: heard.splice(0), toasts });
    },
  };
  Object.assign(window, { stage });
  const Draw = shown.walk && DRAWS[shown.walk.draw];
  return (
    <main data-walk="true">
      {Draw && <div key={shown.turn} style={{ width: `${shown.walk?.width ?? 400}px`, margin: '24px' }}><Draw props={shown.walk?.props ?? {}} /></div>}
    </main>
  );
}

document.documentElement.className = `theme-${new URLSearchParams(location.search).get('theme') ?? 'night'}`;
holdMain();
setRendererFailureSink((_, { area, op }) => { heard.push(['report', [area, op]]); });
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Walked /></I18nProvider>);
