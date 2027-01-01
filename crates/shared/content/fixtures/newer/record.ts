// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
import { DESIGNER_BREATH_MS, DESIGNER_FADE_OUT_MS, anchorDesignerBreath } from '../../../../../src/shared/artifacts/designer-sign';
import type { ViewerEvent, ViewerShowRequest } from '../../../../../src/shared/artifacts/artifact-viewer-protocol';
import { pruneProfileReferencesForColumn } from '../../../../../src/shared/board/board-profile-references';
import type { BoardProfile } from '../../../../../src/shared/types';
import { newerArtifactLinks } from '../record/artifact-links';
import { samples } from '../record/shared';

class Breath { startTime = 0; }

/** The start that a breath gets on a page whose clock began then. */
function breathStart(timeOrigin: number): number {
  const before = ['performance', 'CSSAnimation'].map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)] as const);
  Object.defineProperty(globalThis, 'performance', { value: { timeOrigin }, configurable: true });
  Object.defineProperty(globalThis, 'CSSAnimation', { value: Breath, configurable: true });
  try {
    const breath = new Breath();
    anchorDesignerBreath({ getAnimations: () => [breath] } as unknown as Element);
    return breath.startTime;
  } finally {
    for (const [name, descriptor] of before) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else Reflect.deleteProperty(globalThis, name);
    }
  }
}

// A deleted column is looked for in the Board Profiles on its own board alone.
const profile = (id: string, columns: BoardProfile['columns']): BoardProfile => ({ id, name: `Profile ${id}`, columns });
const testing = { planExitTarget: 'Testing' };

const events: ViewerEvent[] = [
  { type: 'view', x: 1, y: 2, zoom: 1, fitBoard: 'a.html' },
  { type: 'view', x: 1, y: 2, zoom: 1, restBoard: 'a.html' },
  { type: 'escape' },
  { type: 'escape', fromBoard: true },
];

const requests: ViewerShowRequest[] = [
  { version: 'original' },
  {
    version: 3,
    kind: 'canvas',
    view: { x: 1, y: -2.5, zoom: 0.5, fitBoard: 'a.html' },
    labels: { play: 'Play', fit: 'Fit', original: 'Original', copy: 'Copy', wireframe: 'Wireframe', open: 'Open', resolved: 'Resolved', playTip: 'Tip', leaveTip: 'Leave', fitTip: 'Zoom' },
    pdf: 'a.pdf',
    revision: 'lx1',
    beside: 'original',
    insets: { top: 40, bottom: 60 },
    reduceMotion: true,
  },
  { version: 1, view: { x: 1, y: -2.5, zoom: 0.5, fit: 'view' }, labels: { play: 'Play' } as ViewerShowRequest['labels'] },
];

export default {
  ...newerArtifactLinks,
  'viewer-events': samples<ViewerEvent>(events),
  'viewer-show-requests': samples<ViewerShowRequest>(requests),
  'designer-sign-times': { call: (): number[] => [DESIGNER_BREATH_MS, DESIGNER_FADE_OUT_MS], inputs: [[]] },
  'designer-breath-start': {
    call: breathStart,
    inputs: [1, 4999.9, 5001, 1_798_000_001_234.5, 1_798_000_003_734.5].map((timeOrigin): [number] => [timeOrigin]),
  },
  'prune-profile-references': {
    call: (profiles: BoardProfile[], columnId: string, columnName: string, boardColumnIds: string[]) =>
      pruneProfileReferencesForColumn(profiles, { columnId, columnName, boardColumnIds: new Set(boardColumnIds) } as never),
    inputs: [
      // Both boards have a Planning and a Testing.
      [[profile('heavy', { 'home-planning': testing, 'bugs-planning': testing, 'bugs-testing': {} })], 'bugs-testing', 'Testing', ['bugs-planning', 'bugs-testing']],
      [[profile('heavy', { 'home-planning': testing, 'bugs-planning': testing })], 'home-testing', ' TESTING ', ['home-planning', 'home-testing']],
      // Nobody knows the board any more.
      [[profile('heavy', { gone: {}, 'home-planning': testing })], 'gone', 'Testing', []],
    ],
  },
};
