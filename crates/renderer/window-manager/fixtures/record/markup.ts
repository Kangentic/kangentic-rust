// The markup of a layer's parts, as each is drawn first. Two parts belong to other crates, and what stands in for them
// (`fixtures/stand-ins/`) draws what it was given.
import { createElement } from 'react';
import type { ReactElement } from 'react';
import { drawn } from '../../../../../scripts/port-record-page';
import type { Step } from '../../../hooks/fixtures/record/page';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { FootprintResizer, type FootprintEdge } from '../../../../../src/renderer/window-manager/components/FootprintResizer';
import { SnapPreview } from '../../../../../src/renderer/window-manager/components/SnapPreview';
import { TileSplitter } from '../../../../../src/renderer/window-manager/components/TileSplitter';
import { WindowManagerLayer } from '../../../../../src/renderer/window-manager/components/WindowLayer';
import { WindowFrame } from '../../../../../src/renderer/window-manager/components/WindowFrame';
import { WindowManagerProvider, type WindowManagerLayerOptions } from '../../../../../src/renderer/window-manager/context';
import { createSnapPreviewController } from '../../../../../src/renderer/window-manager/dnd/snap-preview-controller';
import { createWindowManagerStore, type WindowManager } from '../../../../../src/renderer/window-manager/store/window-store';
import { pieces } from './pieces';
import { resolveTileLayout } from '../../../../../src/renderer/window-manager/tiling/resolve-layout';

const nothing = () => {};
const overlayRef = { current: null };
const container = { width: 1200, height: 800 };

interface Scene {
  /** What the layer's store is told first. */
  actions: Step[];
  /** The least size of a window. */
  min?: number;
  hostArranged?: boolean;
  /** Whether the layer can show a task. */
  reveals?: boolean;
  /** Whether the layer draws its tasks itself. */
  drawsTasks?: boolean;
  /** What the conversation has read. */
  conversation?: { title: string | null; taskId: string | null; copied: boolean };
  /** What the session store has for a conversation that is open already. */
  sessions?: Record<string, unknown>;
}
/** What a layer is drawn with. */
interface LayerLook { className: string; inert?: boolean; backdrop?: string }
type Part = ['layer', LayerLook] | ['frame', string] | ['frame', string, { left: number; top: number; width: number; height: number }] | ['snap'] | ['seam', number] | ['edge', FootprintEdge];

const drawIn = ({ actions, min = 300, hostArranged, reveals, drawsTasks, conversation, sessions = {} }: Scene, [part, ...of]: Part) => {
  const manager: WindowManager = createWindowManagerStore({ idPrefix: 'w', kind: 'task-detail' });
  for (const [name, ...values] of actions) {
    const state = manager.store.getState() as unknown as Record<string, (...given: unknown[]) => unknown>;
    state[name](...values);
  }
  useBoardStore.setState({ tasks: [], archivedTasks: [] });
  useProjectStore.setState({ currentProject: { id: 'open' } } as never);
  useSessionStore.setState({ conversationSessionId: null, scrollToTurnUuid: null, pendingTuiAnchor: null, sessions: [{ id: 's', taskId: 't', status: 'queued' }], commandBarVisible: false, ...sessions } as never);
  (globalThis as { portConversation?: unknown }).portConversation = conversation;
  const layer: WindowManagerLayerOptions = {
    minSize: { width: min, height: min },
    hostArranged,
    revealTaskDetail: reveals ? nothing : undefined,
    renderTaskDetail: drawsTasks ? ({ titleBarPointerDown: _press, requestClose: _close, ...given }) => createElement('p', null, JSON.stringify(given)) : undefined,
  } as WindowManagerLayerOptions;
  const { windows, tileTree, tileTreeRect } = manager.store.getState();
  const element = (): ReactElement => {
    switch (part) {
      case 'layer': {
        const { className, inert, backdrop } = of[0] as LayerLook;
        return createElement(WindowManagerLayer, {
          manager, layer, portalHostId: 'host', portalHost: {} as HTMLElement, overlayTestId: 'overlay', overlayClassName: className,
          overlayInert: inert, backdrop: backdrop && createElement('p', null, backdrop),
        });
      }
      case 'frame':
        return createElement(WindowFrame, { managedWindow: windows[of[0] as string], containerSize: container, overlayRef, tiledRect: (of[1] ?? null) as never });
      case 'snap':
        return createElement(SnapPreview);
      case 'seam': {
        const { seams } = resolveTileLayout(tileTree!, container, 0, 10);
        return createElement(TileSplitter, { seam: seams[of[0] as number], tileTree: tileTree!, treeSize: container, treeOrigin: { left: 0, top: 0 }, gapPx: 0, seamPx: 10, overlayRef });
      }
      case 'edge':
        return createElement(FootprintResizer, { edge: of[0] as FootprintEdge, tileTree: tileTree!, tileTreeRect, containerSize: container, overlayRef, gapPx: 0, seamPx: 10 });
    }
  };
  // The type asks for the children among the props.
  const html = drawn(createElement(WindowManagerProvider, { manager, layer, snap: createSnapPreviewController(), children: element() }));
  return { manager, html };
};
const draw = (scene: Scene, part: Part): unknown[] => pieces(drawIn(scene, part).html);

/** What is still asked for after the conversation has scrolled, and then after it has used what the terminal showed. */
const consume = (scene: Scene): unknown[] => {
  const { manager } = drawIn(scene, ['frame', 'w-window-1']);
  const { portConsumed } = globalThis as unknown as { portConsumed: Array<() => void> };
  return portConsumed.map((consumed) => {
    consumed();
    const { scrollToTurnUuid, pendingTuiAnchor } = useSessionStore.getState();
    return { window: manager.store.getState().windows['w-window-1'].scrollToTurnUuid ?? null, shared: scrollToTurnUuid, anchor: pendingTuiAnchor };
  });
};

const open = (anchor: string, more: object = {}): Step => ['openWindow', { anchor, title: `Task ${anchor}`, ...more }];
const talk = (more: object = {}): Step => open('s', { kind: 'conversation', ...more });
const one = [open('a')];
const two = [open('a'), open('b')];
const tiled: Step[] = [...two, ['arrangeTiles', ['w-window-1', 'w-window-2']]];
const read = { title: 'Fix "it" & more', taskId: 't', copied: false };
const place = { left: 0, top: 0, width: 595, height: 800 };
const anchor = { sessionId: 's', visibleLines: ['one'], atBottom: false };
const asked = { conversationSessionId: 's', scrollToTurnUuid: 'shared', pendingTuiAnchor: anchor };

export const markupRecordings = {
  markup: {
    call: draw,
    inputs: [
      [{ actions: [] }, ['snap']],
      [{ actions: tiled }, ['seam', 0]],
      [{ actions: tiled, min: 700 }, ['seam', 0]],
      [{ actions: [...two, ['dockIntoWindow', 'w-window-1', 'w-window-2', 'top']] }, ['seam', 0]],
      ...(['left', 'right', 'top', 'bottom'] as const).map((edge) => [{ actions: [...tiled, ['setTileTreeRect', { x: 0.1, y: 0.2, w: 0.5, h: 0.6 }]] }, ['edge', edge]]),
      // A whole layer. It has no size yet when it is first drawn, so its tiles have no place.
      [{ actions: [] }, ['layer', { className: 'fixed' }]],
      [{ actions: two, drawsTasks: true }, ['layer', { className: 'fixed opacity-0', inert: true }]],
      [{ actions: tiled, drawsTasks: true }, ['layer', { className: 'fixed', inert: false }]],
      [{ actions: tiled, drawsTasks: true, hostArranged: true }, ['layer', { className: 'fixed', backdrop: 'behind' }]],
      // The place, the edges and the way in of a window.
      [{ actions: one }, ['frame', 'w-window-1']],
      [{ actions: two }, ['frame', 'w-window-1']],
      [{ actions: [open('a', { title: '' })] }, ['frame', 'w-window-1']],
      [{ actions: [...one, ['maximizeWindow', 'w-window-1']] }, ['frame', 'w-window-1']],
      [{ actions: tiled }, ['frame', 'w-window-1', place]],
      [{ actions: tiled }, ['frame', 'w-window-1']],
      [{ actions: [...one, ['parkWindow', 'w-window-1']] }, ['frame', 'w-window-1']],
      // A window that is brought back does not play its way in.
      [{ actions: [open('a', { skipEnterAnimation: true })] }, ['frame', 'w-window-1']],
      [{ actions: [talk({ skipEnterAnimation: true })] }, ['frame', 'w-window-1']],
      [{ actions: one, hostArranged: true }, ['frame', 'w-window-1']],
      [{ actions: tiled, hostArranged: true }, ['frame', 'w-window-1', place]],
      [{ actions: [...tiled, ['setExpandedWindow', 'w-window-1']], hostArranged: true }, ['frame', 'w-window-1', place]],
      [{ actions: [...tiled, ['setExpandedWindow', 'w-window-1']], hostArranged: true }, ['frame', 'w-window-2', place]],
      [{ actions: [...tiled, ['setExpandedWindow', 'w-window-1']] }, ['frame', 'w-window-1', place]],
      // A task that its layer draws.
      [{ actions: [open('p:a', { initialEdit: true })], drawsTasks: true }, ['frame', 'w-window-1']],
      [{ actions: [open('p:a'), open('p:b'), ['maximizeWindow', 'w-window-1']], drawsTasks: true }, ['frame', 'w-window-1']],
      // A conversation.
      [{ actions: [talk()] }, ['frame', 'w-window-1']],
      [{ actions: [talk()], conversation: read }, ['frame', 'w-window-1']],
      [{ actions: [talk()], conversation: read, reveals: true }, ['frame', 'w-window-1']],
      [{ actions: [talk({ projectId: 'other' })], conversation: { ...read, taskId: null, copied: true }, reveals: true }, ['frame', 'w-window-1']],
      [{ actions: [talk(), open('b')], conversation: { ...read, title: '' } }, ['frame', 'w-window-1']],
      [{ actions: [talk(), open('b'), ['arrangeTiles', ['w-window-1', 'w-window-2']]], conversation: read }, ['frame', 'w-window-1', place]],
      [{ actions: [talk(), ['maximizeWindow', 'w-window-1']], conversation: read }, ['frame', 'w-window-1']],
      // What it is asked to show once.
      [{ actions: [talk({ scrollToTurnUuid: 'turn', conversationTab: { swimlaneId: 'doing' } })], conversation: read, sessions: { conversationSessionId: 's', scrollToTurnUuid: 'shared' } }, ['frame', 'w-window-1']],
      [{ actions: [talk()], conversation: read, sessions: asked }, ['frame', 'w-window-1']],
      [{ actions: [talk()], conversation: read, sessions: { conversationSessionId: 'another', scrollToTurnUuid: 'shared' } }, ['frame', 'w-window-1']],
      // Which tasks have an agent.
      [{ actions: [talk()], conversation: read, sessions: { sessions: [{ id: 's', taskId: 't', status: 'running' }, { id: 'v', taskId: 'u', status: 'suspended' }] } }, ['frame', 'w-window-1']],
      [{ actions: [talk()], conversation: read, sessions: { sessions: [{ id: 's', taskId: 't', status: 'exited' }, { id: 'v', taskId: 'u', status: 'queued' }] } }, ['frame', 'w-window-1']],
    ],
  },
  'conversation-consumed': {
    call: consume,
    inputs: [talk({ scrollToTurnUuid: 'turn' }), talk({ scrollToTurnUuid: '' }), talk()].map((action) => [{ actions: [action], conversation: read, sessions: asked }]),
  },
};
