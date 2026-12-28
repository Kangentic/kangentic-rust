// Runs a list of edits on an annotation session, and says after each what the session holds and whether the edit
// gave back the same one.
import * as model from '../../../../../../src/renderer/components/browser/annotations/annotation-model';
import type { BrowserAnnotationStroke, BrowserPickedElement } from '../../../../../../src/shared/types';

export const PAGE = 'http://localhost:5173/settings';
export const OTHER_PAGE = 'http://localhost:5173/other';

export const line = (fromX: number, fromY: number, toX: number, toY: number): BrowserAnnotationStroke => [{ x: fromX, y: fromY }, { x: toX, y: toY }];

export const element = (selector: string): BrowserPickedElement => ({
  selector, tagName: 'BUTTON', classes: [], role: 'button', accessibleName: selector,
  rect: { x: 0, y: 0, width: 10, height: 10 }, computedStyles: {}, outerHTML: '', ancestors: [],
});

type Edit = { edit: string; element?: BrowserPickedElement; stroke?: BrowserAnnotationStroke; url?: string; note?: string; annotation?: string; item?: string; previous?: string | null; next?: string };

const edited = (session: model.AnnotationSession, step: Edit, createId: () => string): model.AnnotationSession => {
  const { url = '', note = '', annotation = '' } = step;
  switch (step.edit) {
    case 'toggle': return model.toggleElement(session, step.element as BrowserPickedElement, url, createId, note);
    case 'stroke': return model.addStroke(session, step.stroke as BrowserAnnotationStroke, url, createId, note);
    case 'undo': return model.undoLastMark(session);
    case 'remove-item': return model.removeItem(session, annotation, step.item as string);
    case 'remove': return model.removeAnnotation(session, annotation);
    case 'note': return model.setNote(session, annotation, note);
    case 'activate': return model.activate(session, annotation);
    case 'next': return model.startNext(session, url, createId);
    case 'capture': return model.replaceCapture(session, step.previous as string | null, step.next as string, annotation);
    default: throw new Error(step.edit);
  }
};

export const runModel = (start: model.AnnotationSession, edits: Edit[]) => {
  let ids = 0;
  const createId = () => `id-${(ids += 1)}`;
  let session = start;
  return edits.map((step) => {
    const next = edited(session, step, createId);
    const same = next === session;
    const kept = next.annotations.map((annotation) => session.annotations.includes(annotation));
    session = next;
    return {
      same, kept, session,
      canUndo: model.canUndoLastMark(session), canStartNext: model.canStartNext(session),
      active: model.activeAnnotation(session)?.id ?? null,
      sendable: model.sendableAnnotations(session).map((annotation) => annotation.id),
    };
  });
};

const toggle = (selector: string, note?: string, url = PAGE): Edit => ({ edit: 'toggle', element: element(selector), url, note });
const stroke = (points: BrowserAnnotationStroke, note?: string, url = PAGE): Edit => ({ edit: 'stroke', stroke: points, url, note });
const next = (url = PAGE): Edit => ({ edit: 'next', url });
const undo: Edit = { edit: 'undo' };
const note = (annotation: string, text: string): Edit => ({ edit: 'note', annotation, note: text });
const activate = (annotation: string): Edit => ({ edit: 'activate', annotation });
const remove = (annotation: string): Edit => ({ edit: 'remove', annotation });
const removeItem = (annotation: string, item: string): Edit => ({ edit: 'remove-item', annotation, item });
const capture = (previous: string | null, nextId: string, annotation: string): Edit => ({ edit: 'capture', previous, next: nextId, annotation });

const empty = model.EMPTY_SESSION;
const bare = (id: string, text = '', captureId: string | null = null) => ({ id, note: text, url: PAGE, items: [], captureId });
const shaft = line(470, 280, 250, 228);
const head = line(252, 230, 270, 215);
const circle = line(700, 600, 760, 640);

export const modelInputs: [model.AnnotationSession, Edit[]][] = [
  // The first mark takes the note typed before it. A later annotation does not.
  [empty, [toggle('#save', 'Fix the spacing'), next(), toggle('#other', 'not used', OTHER_PAGE), toggle('#third', 'not used', PAGE)]],
  [empty, [stroke(shaft, 'A note'), toggle('#save')]],
  // An empty annotation moves to the page of its first stroke, and stays there.
  [empty, [toggle('#a'), next(PAGE), stroke(shaft, undefined, OTHER_PAGE), stroke(head, undefined, PAGE)]],
  // Several marks in one, and the next one.
  [empty, [toggle('#save'), toggle('#cancel'), stroke(line(300, 300, 400, 300)), next(), toggle('#email')]],
  // The same element again goes out, also as the last one, with and without a note.
  [empty, [toggle('#save', 'keep me'), toggle('#cancel'), toggle('#save'), toggle('#cancel'), toggle('#cancel', '', OTHER_PAGE)]],
  [empty, [toggle('#save'), toggle('#save'), toggle('#b', '', OTHER_PAGE)]],
  // Strokes that join, and one that does not.
  [empty, [stroke(shaft), stroke(circle), stroke(head), undo, undo, undo, undo]],
  [empty, [stroke([]), stroke([{ x: 1, y: 1 }]), stroke([{ x: 2, y: 2 }]), toggle('#a'), stroke([{ x: 3, y: 3 }]), undo, undo]],
  // Undo.
  [empty, [undo, toggle('#save'), undo, toggle('#save', 'a note'), undo, undo]],
  [empty, [toggle('#a', 'first note'), toggle('#b'), next(), undo, undo, undo]],
  [empty, [toggle('#a'), next(), undo]],
  [{ annotations: [bare('a')], activeId: 'a' }, [undo, toggle('#a'), undo]],
  [{ annotations: [bare('a', 'text'), bare('b')], activeId: 'b' }, [undo]],
  [{ annotations: [bare('a', 'text'), bare('b', 'more')], activeId: null }, [undo, toggle('#a', 'not used'), undo, undo]],
  [{ annotations: [bare('a'), bare('b'), bare('c')], activeId: 'c' }, [undo, activate('a')]],
  // Items and annotations taken out.
  [empty, [toggle('#save'), toggle('#cancel'), removeItem('id-1', 'id-2'), removeItem('id-1', 'missing'), removeItem('missing', 'id-3'), removeItem('id-1', 'id-3')]],
  [empty, [toggle('#a'), next(), toggle('#b'), next(), toggle('#c'), remove('id-5'), remove('missing'), remove('id-1'), remove('id-3')]],
  [empty, [toggle('#a'), next(), toggle('#b'), activate('id-1'), remove('id-1'), remove('id-3')]],
  // An empty active annotation is the next one, until it has a note.
  [empty, [next(), next(), toggle('#a'), next(), next(), note('id-4', ' \u00a0\ufeff'), next(), note('id-4', 'something'), note('id-4', 'something'), note('missing', 'x'), next()]],
  // An empty one goes when another becomes active.
  [empty, [toggle('#a'), next(), activate('id-3'), activate('missing'), activate('id-1')]],
  // The most there can be.
  [empty, [...Array.from({ length: 20 }, (_, index) => (index === 0 ? [toggle('#e0')] : [next(), toggle(`#e${index}`)])).flat(), next(), toggle('#extra'), note('id-1', 'x')]],
  [{ annotations: Array.from({ length: 20 }, (_, index) => bare(`a${index}`, 'x')), activeId: null }, [toggle('#a'), stroke(shaft), next(), undo]],
  // Captures.
  [empty, [toggle('#a'), capture(null, 'aaaa', 'id-1'), next(), toggle('#b'), capture('aaaa', 'bbbb', 'id-3'), capture(null, 'cccc', 'missing'), capture('bbbb', 'dddd', 'missing')]],
  [{ annotations: [bare('a', 'x', ''), bare('b', 'x', null)], activeId: 'a' }, [capture('', 'next', 'b')]],
];

const annotated = (id: string) => ({ ...bare(id, `Note ${id}`), items: [{ id: `${id}-1`, kind: 'element' as const, element: element('#a') }, { id: `${id}-2`, kind: 'drawing' as const, strokes: [shaft] }] });

export const draftInputs: Parameters<typeof model.sessionFromDraft>[] = [
  [null],
  [{ version: 1, annotations: [], activeId: 'a' }],
  [{ version: 1, annotations: [annotated('a'), annotated('b')], activeId: 'a' }],
  [{ version: 1, annotations: [annotated('a'), annotated('b')], activeId: 'missing' }],
  [{ version: 1, annotations: [annotated('a'), annotated('b')], activeId: null }],
  [{ version: 1, annotations: Array.from({ length: 22 }, (_, index) => bare(`a${index}`)), activeId: 'a21' }],
  [{ version: 1, annotations: Array.from({ length: 22 }, (_, index) => bare(`a${index}`)), activeId: 'a3' }],
];
