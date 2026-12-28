/**
 * Stand-ins for what other crates own. The files beside this one say for which.
 *
 * A component is an `other-part` with its name and what it was given. `tests/shared/others.rs` draws the same.
 */
import { createElement, useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react';
import { registerTerminalFind, setTerminalFindOpen } from '../../../../../../src/renderer/utils/terminal-find-registry';

type Note = (...line: unknown[]) => void;
let note: Note = () => undefined;
/** Hears what is called here, besides what is drawn. */
export const listen = (listener: Note): void => { note = listener; };

/** With sorted keys, and without what has no value. */
function plain(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(plain);
  if (typeof value !== 'object' || value === null) return value;
  const members = Object.entries(value).filter(([, member]) => member !== undefined && member !== null && typeof member !== 'function');
  return Object.fromEntries(members.sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, plain(member)]));
}
const part = (of: string, given: object, onClick?: () => void) => createElement('other-part', { 'data-testid': of, given: JSON.stringify(plain(given)), onClick });

export const commandTerminalSummaryLabel = (count: number, tone: string) => `${count} terminals, ${tone}`;
export const usePromptSender = () => ({ toCommandTerminal: (sessionId: string, promptId: string) => note('sends prompt', sessionId, promptId) });
export const closeBrowserForTask = (ownerKey: string, projectId: string) => { note('closes browser', ownerKey, projectId); return Promise.resolve(); };
export const browserBadgeKind = (crash: string | undefined, driving: boolean) => (crash !== undefined ? 'problems' : driving ? 'running' : 'idle');

/** Its edge stands where a percentage is no round number. A press starts the drag, and the next one ends it. */
export const useTaskSplitResize = (ownerKey: string) => {
  const [isResizing, setIsResizing] = useState(false);
  return { ratio: 0.58, isResizing, onResizeStart: () => { note('resizes', ownerKey); setIsResizing(!isResizing); } };
};

let overflow: string[] = [];
/** Puts these buttons of a header into its menu, as if they had no room. */
export const hidePills = (ids: string[]): void => { overflow = ids; };
interface Pill { id: string; priority: number }
export const useHeaderPillOverflow = (_header: object, _leading: object, _trailing: object, _title: object, _pills: object, pills: Pill[], { frozen }: { frozen: boolean }) => {
  const given = JSON.stringify([pills.map(({ id, priority }) => [id, priority]), frozen]);
  useEffect(() => note('pills', ...(JSON.parse(given) as unknown[])), [given]);
  return new Set(overflow.filter((id) => pills.some((pill) => pill.id === id)));
};

interface Checkout { target: { slot: string }; projectId: string | null; projectPath: string; baseBranch: string; sessionId: string | null }
interface Git { given: object; state: string | null; dialogs: ReactNode }
/** Every folder has two changed files. */
export const useGitActions = (checkout: Checkout | null): Git => {
  const given = checkout ? { slot: checkout.target.slot, projectId: checkout.projectId, projectPath: checkout.projectPath, baseBranch: checkout.baseBranch, sessionId: checkout.sessionId } : {};
  return { given, state: checkout && 'changed', dialogs: checkout && part('GitDialogs', given) };
};
export const GitMenuItems = ({ git, close }: { git: Git; close: () => void }) => part('GitMenuItems', git.given, close);
export const changesBadgeKind = (_problems: number, _ready: boolean, state: string | null) => (state ? 'uncommitted' : null);
export const useChangesFacts = (_problems: number, _ready: boolean, state: string | null) => (state ? [{ id: 'uncommitted', label: '2 uncommitted files' }] : []);

interface Palette { cwd?: string; onSelect: (command: object) => void; onClose: () => void }
/** A click on the first part picks a command. The part beside it closes the list. */
export const CommandPalettePopover = ({ cwd, onSelect, onClose }: Palette) => [
  <Part key="menu" of="CommandPalettePopover" given={{ cwd }} onClick={() => onSelect({ name: 'review', displayName: '/review', description: 'Reads the changes', argumentHint: '', source: 'command' })} />,
  <Part key="close" of="CommandPalettePopoverClose" given={{}} onClick={onClose} />,
];
const Part = ({ of, given, onClick }: { of: string; given: object; onClick: () => void }) => part(of, given, onClick);

interface Changes { entityId: string; projectPath: string; baseBranch: string; gitTarget: { target: { slot: string }; projectId: string | null; sessionId: string | null } }
export const ChangesPanel = ({ entityId, projectPath, baseBranch, gitTarget }: Changes) => part('ChangesPanel', {
  entityId, projectPath, baseBranch, slot: gitTarget.target.slot, projectId: gitTarget.projectId, sessionId: gitTarget.sessionId,
});
interface Shell { sessionId: string; panelMode: string; onExpand: () => void; onCollapse: () => void; popOutParams?: object }
/** A click does what the panel's own button does. */
export const ShellPane = ({ sessionId, panelMode, onExpand, onCollapse, popOutParams }: Shell) => part('ShellPane', { sessionId, panelMode, popOutParams }, panelMode === 'expanded' ? onCollapse : onExpand);
export const ContextBar = (given: { sessionId: string; agentFallback: string | null }) => part('ContextBar', given);

let panes = 0;
/** Says which one it is: one that was taken away and drawn again has lost its page, and has another number. */
export const BrowserPane = (given: { sessionId: string; taskId: string; cwd: string; projectId: string; visibility: string }) => {
  const [pane] = useState(() => { panes += 1; return panes; });
  return part('BrowserPane', { ...given, pane });
};
/** A scene and a walk count their own. */
export const startOver = (): void => { panes = 0; overflow = []; };

export const resolveTerminalBackground = (colors: { background?: string } | undefined) => colors?.background || '#0c0c0c';
export const resolveTerminalForeground = (colors: { foreground?: string } | undefined) => colors?.foreground || '#e4e4e7';
interface Options {
  sessionId: string; fontFamily: string; fontSize: number; lineHeight?: number; cursorStyle: string; colors: object; shellName?: string; pasteImageCapability?: { pastedImageNativeExtensions?: string[]; pastedImageReferenceTemplate?: string };
  linkBrowser: { open: (url: string) => void } | null;
}
/** A text field that takes the keyboard as a terminal does, and a link in it. It writes down what is asked of it. */
export const useTerminal = (options: Options) => {
  const { sessionId } = options;
  const terminalRef = useRef<HTMLDivElement>(null);
  const latest = useRef(options);
  useEffect(() => { latest.current = options; });
  const terminal = useMemo(() => {
    let field: HTMLElement | null = null;
    let suppressed: boolean | null = null;
    const say: Note = (...line) => note('terminal', sessionId, ...line);
    return {
      initTerminal: () => {
        const pane = terminalRef.current;
        if (!pane) return;
        const { fontFamily, fontSize, lineHeight, cursorStyle, colors, shellName, pasteImageCapability: images, linkBrowser } = latest.current;
        say('init', plain({
          fontFamily, fontSize, lineHeight, cursorStyle, colors, shellName, hasBrowser: linkBrowser !== null,
          images: images && { extensions: images.pastedImageNativeExtensions, template: images.pastedImageReferenceTemplate },
        }));
        pane.innerHTML = '<div class="xterm"><textarea class="xterm-helper-textarea" aria-label="Terminal input"></textarea><button data-testid="terminal-link">Link</button></div>';
        field = pane.querySelector('textarea');
        pane.querySelector('button')?.addEventListener('click', () => latest.current.linkBrowser?.open('https://example.com/docs'));
      },
      fit: () => say('fit'),
      flushResize: () => say('flush'),
      focus: () => { say('focus'); field?.focus(); },
      paste: (text: string) => { say('paste', text); return true; },
      getDimensions: () => (field ? { cols: 100, rows: 30 } : null),
      reloadScrollback: () => say('reload'),
      suppressDataRef: {
        set current(suppress: boolean) {
          if (suppressed !== suppress) say('suppress', suppress);
          suppressed = suppress;
        },
      },
    };
  }, [sessionId]);
  return { terminalRef, ...terminal, find: terminal };
};
export const useTerminalFileDrop = (sessionId: string, focus: () => void, paste: (text: string) => boolean, shellName?: string) => ({ sessionId, focus, paste, shellName });
/** A click drops a file. */
export const FileDropOverlay = ({ sessionId, focus, paste, shellName }: ReturnType<typeof useTerminalFileDrop>) => part('FileDropOverlay', { sessionId, shellName }, () => { if (paste('/drop/a.png')) focus(); });
export const useTerminalRefit = () => undefined;
/** Its button in the header opens and closes it. */
export const TerminalFindBar = ({ sessionId }: { sessionId: string; terminalRef: RefObject<HTMLElement | null> }) => {
  const [open, setOpen] = useState(false);
  useEffect(() => registerTerminalFind(sessionId, () => setOpen((was) => !was)), [sessionId]);
  useEffect(() => setTerminalFindOpen(sessionId, open), [sessionId, open]);
  return open ? part('TerminalFindBar', { sessionId }) : null;
};
