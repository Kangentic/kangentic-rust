/**
 * Errors a page of the app may throw that harm nothing and nobody can stop: two of the diff editor's
 * own, one when it closes and one when it colors a file from the middle. The demo's specs leave them
 * out when they check that a scene ran without an error. A copy of the app's own list.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

export const BENIGN_RENDERER_ERRORS: RegExp[] = [
  /TextModel got disposed before DiffEditorWidget model got reset/,
  /trying to pop an empty stack/,
];

/** Whether `error`, an Error or its text, is one of them. */
export function isBenignRendererError(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error);
  return BENIGN_RENDERER_ERRORS.some((pattern) => pattern.test(message));
}
