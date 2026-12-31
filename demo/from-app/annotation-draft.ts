/**
 * The app's check of a saved annotation draft: what of it the Browser pane can draw and Send can
 * describe. A copy of the app's own.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

import type { BrowserAnnotation, BrowserAnnotationDraft } from './types';

const CAPTURE_ID_PATTERN = /^[0-9a-f]{16}$/;

function isRecord(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === 'object' && !Array.isArray(value);
}

function isFiniteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

function isStroke(value: unknown): boolean {
  return Array.isArray(value)
    && value.every((point) => isRecord(point) && isFiniteNumber(point.x) && isFiniteNumber(point.y));
}

/** Every field the pane and the Send prompt read off a selected element. */
function isPickedElement(value: unknown): boolean {
  if (!isRecord(value)) return false;
  const rect = value.rect;
  return typeof value.selector === 'string'
    && typeof value.tagName === 'string'
    && Array.isArray(value.classes)
    && Array.isArray(value.ancestors)
    && isRecord(value.computedStyles)
    && typeof value.outerHTML === 'string'
    && isRecord(rect)
    && isFiniteNumber(rect.x)
    && isFiniteNumber(rect.y)
    && isFiniteNumber(rect.width)
    && isFiniteNumber(rect.height);
}

function isAnnotationItem(value: unknown): boolean {
  if (!isRecord(value) || typeof value.id !== 'string') return false;
  if (value.kind === 'element') return isPickedElement(value.element);
  if (value.kind === 'drawing') return Array.isArray(value.strokes) && value.strokes.every(isStroke);
  return false;
}

function isAnnotation(value: unknown): value is BrowserAnnotation {
  if (!isRecord(value)) return false;
  return typeof value.id === 'string'
    && typeof value.note === 'string'
    && typeof value.url === 'string'
    && Array.isArray(value.items)
    && value.items.every(isAnnotationItem)
    && (value.captureId === null || (typeof value.captureId === 'string' && CAPTURE_ID_PATTERN.test(value.captureId)));
}

export function normalizeAnnotationDraft(value: unknown): BrowserAnnotationDraft | null {
  if (!isRecord(value) || value.version !== 1 || !Array.isArray(value.annotations)) return null;
  const annotations = value.annotations.filter(isAnnotation);
  if (annotations.length === 0) return null;
  const activeId = typeof value.activeId === 'string' && annotations.some((annotation) => annotation.id === value.activeId)
    ? value.activeId
    : null;
  return { version: 1, annotations, activeId };
}
