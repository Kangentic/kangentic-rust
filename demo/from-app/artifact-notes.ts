/**
 * The notes of a Send in the Artifacts view: checked, then written as the lines an agent reads.
 * A copy of the app's own functions, so a visitor's notes compare with the block a recording pasted.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

/** A rectangle on one board, in the board's own CSS pixels. */
export interface ArtifactNoteRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** A board's width and height, in its own CSS pixels. */
export interface ArtifactBoardSize {
  width: number;
  height: number;
}

/** One numbered note on an artifact. */
export interface ArtifactNoteInput {
  number: number;
  text: string;
  /** The board it marks (0-based), or null for a note on the whole artifact or a page. */
  board: number | null;
  /** The board's title, as the canvas names it. */
  boardTitle?: string;
  /** The element a click picked: a CSS selector and the start of its text. */
  selector?: string;
  elementText?: string;
  /** What a drag drew, or the picked element's box. */
  rect?: ArtifactNoteRect;
  /** Each separate shape the note drew, in the board's pixels. A shape may reach past the board's edges. */
  drawn?: ArtifactNoteRect[];
  /** The board's size when the note drew on it, so the message can say what reaches past its edges. */
  boardSize?: ArtifactBoardSize;
  /** The version the note was written on, when it is not the one the message names. */
  version?: number | 'original';
}

const MAX_NOTES = 50;
const MAX_NOTE_CHARS = 4_000;
/** The most strokes one mark keeps. */
const VIEWER_MAX_STROKES = 40;

function isFiniteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

function checkedRect(value: unknown): ArtifactNoteRect | undefined {
  const rect = typeof value === 'object' && value !== null ? value as Record<string, unknown> : null;
  return rect && isFiniteNumber(rect.x) && isFiniteNumber(rect.y) && isFiniteNumber(rect.width) && isFiniteNumber(rect.height)
    ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height }
    : undefined;
}

function checkedBoardSize(value: unknown): ArtifactBoardSize | undefined {
  const size = typeof value === 'object' && value !== null ? value as Record<string, unknown> : null;
  return size && isFiniteNumber(size.width) && isFiniteNumber(size.height) && size.width > 0 && size.height > 0
    ? { width: size.width, height: size.height }
    : undefined;
}

/** The notes, checked: a malformed one is left out. */
export function checkedNotes(value: unknown): ArtifactNoteInput[] {
  if (!Array.isArray(value)) return [];
  const notes: ArtifactNoteInput[] = [];
  for (const entry of value.slice(0, MAX_NOTES)) {
    if (typeof entry !== 'object' || entry === null) continue;
    const note = entry as Record<string, unknown>;
    if (typeof note.text !== 'string' || note.text.trim() === '' || !isFiniteNumber(note.number)) continue;
    const board = isFiniteNumber(note.board) && note.board >= 0 ? Math.floor(note.board) : null;
    const rect = checkedRect(note.rect);
    const drawn = Array.isArray(note.drawn)
      ? note.drawn.slice(0, VIEWER_MAX_STROKES).map(checkedRect).filter((shape): shape is ArtifactNoteRect => shape !== undefined)
      : [];
    const boardSize = drawn.length > 0 ? checkedBoardSize(note.boardSize) : undefined;
    notes.push({
      number: Math.floor(note.number),
      text: note.text.slice(0, MAX_NOTE_CHARS),
      board,
      ...(typeof note.boardTitle === 'string' ? { boardTitle: note.boardTitle.slice(0, 200) } : {}),
      ...(typeof note.selector === 'string' ? { selector: note.selector.slice(0, 300) } : {}),
      ...(typeof note.elementText === 'string' ? { elementText: note.elementText.slice(0, 120) } : {}),
      ...(rect ? { rect } : {}),
      ...(drawn.length > 0 ? { drawn } : {}),
      ...(boardSize ? { boardSize } : {}),
      ...(note.version === 'original' || (isFiniteNumber(note.version) && note.version >= 1) ? { version: note.version === 'original' ? 'original' as const : Math.floor(note.version) } : {}),
    });
  }
  return notes;
}

/** A board's letter, by its place on the canvas: A, B ... Z, then AA, AB. */
function boardLetter(boardIndex: number): string {
  let letter = '';
  let remaining = boardIndex;
  do {
    letter = String.fromCharCode(65 + (remaining % 26)) + letter;
    remaining = Math.floor(remaining / 26) - 1;
  } while (remaining >= 0);
  return letter;
}

/** How far a drawn shape reaches past each edge of its board, in words, or '' when it stays on it. */
function pastEdges(shape: ArtifactNoteRect, board: ArtifactBoardSize | undefined): string {
  if (!board) return '';
  const reach = [
    { size: -shape.x, side: 'left of' },
    { size: -shape.y, side: 'above' },
    { size: shape.x + shape.width - board.width, side: 'right of' },
    { size: shape.y + shape.height - board.height, side: 'below' },
  ].filter((edge) => Math.round(edge.size) >= 1).map((edge) => `${Math.round(edge.size)} px ${edge.side}`);
  return reach.length > 0 ? ` (reaches ${reach.join(' and ')} the board)` : '';
}

/** One shape the note drew: the box around it, and what of it is past the board. */
function formatShape(shape: ArtifactNoteRect, board: ArtifactBoardSize | undefined): string {
  const left = Math.round(shape.x);
  const top = Math.round(shape.y);
  return `drawn at x ${left} to ${left + Math.round(shape.width)}, y ${top} to ${top + Math.round(shape.height)}${pastEdges(shape, board)}`;
}

/** One note as a line: its number, where it points, then what it says. */
export function formatNote(note: ArtifactNoteInput, boardFiles: readonly string[] = []): string {
  const where: string[] = [];
  // Written on another version than the message names, so the place is on that one.
  if (note.version !== undefined) where.push(note.version === 'original' ? 'on the Original' : `on v${note.version}`);
  // By the letter the view shows, so a note's "A2" and its place name the same board.
  // Its file too, unless the note is on a version whose files these are not.
  if (note.board !== null) {
    const file = note.version === undefined ? boardFiles[note.board] : undefined;
    where.push(`board ${boardLetter(note.board)}${note.boardTitle ? ` "${note.boardTitle}"` : ''}${file ? ` in ${file}` : ''}`);
  }
  if (note.selector) where.push(note.elementText ? `element ${note.selector} ("${note.elementText}")` : `element ${note.selector}`);
  // A drawing goes beside the element it marks, never in its place: a line drawn in from past the board says where it came from.
  for (const shape of note.drawn ?? []) where.push(formatShape(shape, note.boardSize));
  if (!note.selector && !note.drawn && note.rect) where.push(`area x ${Math.round(note.rect.x)}, y ${Math.round(note.rect.y)}, ${Math.round(note.rect.width)} by ${Math.round(note.rect.height)}`);
  const place = where.length > 0 ? `[${where.join(', ')}] ` : '';
  return `${note.number}. ${place}${note.text.trim()}`;
}
