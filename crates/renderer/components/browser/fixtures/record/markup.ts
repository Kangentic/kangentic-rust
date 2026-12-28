// The markup of the small screens of the pane, each as it is drawn first, and the two sums of the annotations.
import { createElement } from 'react';
import type { ComponentProps } from 'react';
import { drawn } from '../../../../../../scripts/port-record-page';
import { pieces } from '../../../../window-manager/fixtures/record/pieces';
import { element, line, OTHER_PAGE, PAGE } from './model';
import { BrowserCrashedState } from '../../../../../../src/renderer/components/browser/BrowserCrashedState';
import { BrowserEmptyState } from '../../../../../../src/renderer/components/browser/BrowserEmptyState';
import { AnnotationBar, nearestCorner } from '../../../../../../src/renderer/components/browser/annotations/AnnotationBar';
import { AnnotationComposer, annotationRowsMaxHeight } from '../../../../../../src/renderer/components/browser/annotations/AnnotationComposer';

const nothing = () => {};

type Bar = Pick<ComponentProps<typeof AnnotationBar>, 'corner' | 'markActive' | 'canUndo' | 'faded'>;
type Composer = Pick<ComponentProps<typeof AnnotationComposer>, 'rows' | 'canStartNext' | 'atCap' | 'modeActive' | 'rowsMaxHeight' | 'sending' | 'sendableCount'>;
type Screen = ['crashed', 'out-of-memory' | 'crashed'] | ['empty', 'win32' | 'darwin'] | ['bar', Bar] | ['composer', Composer];

const draw = (...[name, given]: Screen): unknown[] => {
  switch (name) {
    case 'crashed':
      return pieces(drawn(createElement(BrowserCrashedState, { kind: given, onReload: nothing })));
    case 'empty': {
      const { electronAPI } = window as unknown as { electronAPI: object };
      Object.assign(window, { electronAPI: { platform: given } });
      const html = drawn(createElement(BrowserEmptyState, { onSubmit: nothing }));
      Object.assign(window, { electronAPI });
      return pieces(html);
    }
    case 'bar':
      return pieces(drawn(createElement(AnnotationBar, { ...given, onCornerChange: nothing, onToggleMark: nothing, onUndo: nothing })));
    case 'composer':
      return pieces(drawn(createElement(AnnotationComposer, {
        ...given, onSelect: nothing, onNoteChange: nothing, onNext: nothing, onRemove: nothing, onRemoveItem: nothing, onHoverAnnotation: nothing, onHoverItem: nothing,
        onClear: nothing, onSend: nothing, onActiveNoteFocused: nothing,
      })));
  }
};

const bar: Bar = { corner: 'top-right', markActive: false, canUndo: false, faded: false };
const picked = (id: string) => ({ id, kind: 'element' as const, element: element(`#${id}`) });
const drawing = (id: string) => ({ id, kind: 'drawing' as const, strokes: [line(0, 0, 10, 10)] });
const row = (number: number, change: Partial<Composer['rows'][number]> = {}) => ({ id: `id-${number}`, number, note: '', active: false, onPage: true, url: PAGE, items: [], ...change });
const composer: Composer = { rows: [], canStartNext: false, atCap: false, modeActive: false, rowsMaxHeight: 148, sending: false, sendableCount: 0 };
const rows = [
  row(1, { note: 'Say "hi" & <go>', items: [picked('a'), picked('b'), drawing('c')] }),
  row(3, { active: true, items: [drawing('d')] }),
  row(4, { note: '  ', onPage: false, url: OTHER_PAGE }),
  row(5, { active: true, note: 'x', onPage: false, items: [picked('e')], url: 'http://localhost:5173/' }),
];

export const markupRecordings = {
  markup: {
    call: draw,
    inputs: [
      ['crashed', 'out-of-memory'],
      ['crashed', 'crashed'],
      ['empty', 'win32'],
      ['empty', 'darwin'],
      ...(['top-right', 'top-left', 'bottom-right', 'bottom-left'] as const).map((corner): Screen => ['bar', { ...bar, corner }]),
      ['bar', { ...bar, markActive: true, canUndo: true, faded: true }],
      ['composer', composer],
      ['composer', { ...composer, rows, canStartNext: true, sendableCount: 3 }],
      ['composer', { ...composer, rows, atCap: true, modeActive: true, rowsMaxHeight: 42, sendableCount: 1, sending: true }],
      ['composer', { ...composer, rows: [row(1)], sending: true }],
    ] as Screen[],
  },
  'nearest-corner': {
    call: nearestCorner,
    inputs: [[10, 10], [390, 10], [10, 290], [390, 290], [200, 150], [199.9, 149.9], [-5, 500]].map(([x, y]): [number, number, number, number] => [x, y, 400, 300]),
  },
  'rows-max-height': {
    call: annotationRowsMaxHeight,
    inputs: [0, -1, 1, 275, 284, 285, 300, 320.7, 390, 449, 450, 451, 900].map((height): [number] => [height]),
  },
};
