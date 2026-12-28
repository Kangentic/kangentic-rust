// In place of the terminal, which another crate has: a text field that says what its pane asks of it. The recordings
// and the walks draw with it, and `examples/pages/play.rs` is the same for the port.
import { useCallback, useMemo, useRef } from 'react';
import type { PastedImageCapability } from '../../../../../../../../../src/shared/types';

type Listener<Value> = (value: Value) => void;
interface Results { resultIndex: number; resultCount: number }

/** What a walk sets, and what hears of it. */
export interface TerminalPlay {
  hear(...what: unknown[]): void;
  mayFocus: boolean;
  /** What the session printed before never comes, until a walk says `settle`. */
  holdReplay: boolean;
  fileDrag: boolean;
  reach: { alternate: boolean; lines: number };
  /** The matches of each text. */
  finds: Record<string, Results>;
  openHistory(): Promise<boolean>;
  onSettle: Set<() => void>;
  onResults: Set<Listener<Results>>;
  onBuffer: Set<() => void>;
  onResizeSettled: Set<() => void>;
}
/** There is none in a recording, which draws once and runs no effect. */
export const play = (): TerminalPlay | undefined => (globalThis as { terminalPlay?: TerminalPlay }).terminalPlay;

const REPLAY_MS = 50;

export const resolveTerminalBackground = (colors?: { background?: string | null }): string => colors?.background || '#0c0c0c';
export const resolveTerminalForeground = (colors?: { foreground?: string | null }): string => colors?.foreground || '#e4e4e7';

interface Options {
  sessionId: string | null;
  fontFamily?: string;
  fontSize?: number;
  lineHeight?: number;
  cursorStyle?: string;
  colors?: object;
  shellName?: string;
  releaseEscapeWhenPointerOutside?: boolean;
  pasteImageCapability?: PastedImageCapability;
  onScrollbackSettled?: () => void;
  linkBrowser?: unknown;
}

export function useTerminal(options: Options) {
  const latest = useRef(options);
  latest.current = options;
  const terminalRef = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement | null>(null);
  const scrollbackPending = useRef(false);
  const suppressed = useRef<boolean | null>(null);
  const { sessionId, fontFamily, fontSize, lineHeight, cursorStyle, shellName, releaseEscapeWhenPointerOutside } = options;
  const colors = JSON.stringify(options.colors ?? {});
  const initTerminal = useCallback(() => {
    const pane = terminalRef.current;
    if (!pane) return;
    const { pasteImageCapability: images, linkBrowser } = latest.current;
    play()?.hear('init', sessionId, fontFamily, fontSize, lineHeight ?? null, cursorStyle, shellName ?? null, Boolean(releaseEscapeWhenPointerOutside), images?.pastedImageReferenceTemplate ?? null, Boolean(linkBrowser));
    field.current?.remove();
    field.current = document.createElement('textarea');
    field.current.dataset.testid = 'terminal-field';
    field.current.setAttribute('style', 'width: 100%; height: 100%; display: block;');
    pane.append(field.current);
    scrollbackPending.current = true;
    const settle = () => {
      play()?.onSettle.delete(settle);
      if (!scrollbackPending.current) return;
      scrollbackPending.current = false;
      latest.current.onScrollbackSettled?.();
    };
    play()?.onSettle.add(settle);
    if (!play()?.holdReplay) setTimeout(settle, REPLAY_MS);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the colors count by their values
  }, [sessionId, fontFamily, fontSize, lineHeight, cursorStyle, colors, shellName, releaseEscapeWhenPointerOutside]);
  const fit = useCallback(() => play()?.hear('fit'), []);
  const flushResize = useCallback(() => play()?.hear('flush'), []);
  const focus = useCallback(() => {
    play()?.hear('focus');
    field.current?.focus();
  }, []);
  const paste = useCallback((text: string) => {
    play()?.hear('paste', text);
    return true;
  }, []);
  const reloadScrollback = useCallback((reload?: { skipResize?: boolean }) => play()?.hear('reload', Boolean(reload?.skipResize)), []);
  const suppressDataRef = useMemo(() => ({
    get current() { return Boolean(suppressed.current); },
    set current(value: boolean) {
      if (suppressed.current !== value) play()?.hear('suppress', value);
      suppressed.current = value;
    },
  }), []);
  const find = useMemo(() => {
    const listen = <Call,>(calls: Set<Call> | undefined, call: Call) => {
      calls?.add(call);
      return () => { calls?.delete(call); };
    };
    return {
      find: (query: string, direction: string) => {
        play()?.hear('find', query, direction);
        const results = play()?.finds[query];
        if (results) for (const call of [...play()!.onResults]) call(results);
      },
      clear: () => play()?.hear('clear'),
      focusTerminal: () => focus(),
      readReach: () => ({ ...(play()?.reach ?? { alternate: false, lines: 0 }) }),
      openHistory: () => {
        play()?.hear('openHistory');
        return play()?.openHistory() ?? Promise.resolve(false);
      },
      closeHistory: () => play()?.hear('closeHistory'),
      onResults: (call: Listener<Results>) => listen(play()?.onResults, call),
      onBufferChange: (call: () => void) => listen(play()?.onBuffer, call),
    };
  }, [focus]);
  return { terminalRef, initTerminal, fit, flushResize, focus, paste, reloadScrollback, scrollbackPending, suppressDataRef, getDimensions: () => null, find };
}
