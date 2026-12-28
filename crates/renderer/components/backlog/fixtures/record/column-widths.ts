// How wide the backlog's columns are and how many labels fit, with the letters and the cases of
// `tests/unit/{backlog-column-widths,backlog-label-fit}.test.ts` and some at the edges.
import { fitLabels, labelPillWidthPx, layoutLabels, priorityColumnWidthPx, updatedColumnWidthPx } from '../../../../../../src/renderer/components/backlog/view/column-widths';
import type { TextMeasurer } from '../../../../../../src/renderer/components/backlog/view/column-widths';

// The heads ask the page for its font, and the letters here do not depend on it.
Object.assign(globalThis, { getComputedStyle: () => ({ fontFamily: 'sans-serif' }) });

// A dot is narrower, so that a width is not always a whole number.
const measure: TextMeasurer = (text, font, letterSpacingPx = 0) => {
  const dots = text.split('.').length - 1;
  return (text.length - dots) * (font.startsWith('500 ') ? 15 : 10) + dots * 2.25 + letterSpacingPx * text.length;
};
const chipWidth = (hiddenCount: number) => labelPillWidthPx(`+${hiddenCount}`, false, measure, 'sans-serif');

const heads = ['A', '', 'Priority', 'PRIORITATSSTUFE-ZUGEORDNET', 'Größe', 'Priorität 🎯'];
const dates = [['now', '3 days ago', '11 months ago'], [], ['']];
const same = (count: number, width: number) => Array.from({ length: count }, () => width);
const rooms = [-10, 0, 40, 74, 78, 84, 100, 118, 120, 130, 140, 147, 148, 157, 158, 159, 236, 1000];
const labels = [['aaaa', 'bbbb', 'cccc'], ['aaaa', 'bbbb'], ['bug', 'ui'], [], ['infrastructure-and-self-hosting-follow-ups'], ['infrastructure-and-self-hosting-follow-ups', 'mcp'], ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm']];
const colors: Record<string, string>[] = [{}, { aaaa: '#3b82f6' }, { aaaa: '', bbbb: '#3b82f6' }];

export const columnWidths = {
  'priority-column-width': {
    call: (head: string, levelCount: number) => priorityColumnWidthPx(head, levelCount, measure),
    inputs: heads.flatMap((head) => [0, 1, 5, 7].map((levelCount) => [head, levelCount])),
  },
  'updated-column-width': {
    call: (head: string, samples: string[]) => updatedColumnWidthPx(head, samples, measure),
    inputs: heads.flatMap((head) => dates.map((samples) => [head, samples])),
  },
  'label-pill-width': {
    call: (text: string, colored: boolean) => labelPillWidthPx(text, colored, measure, 'sans-serif'),
    inputs: ['feature', 'a', '', '🎯', 'v1.2', '1.2.3'].flatMap((text) => [[text, false], [text, true]]),
  },
  'fit-labels': {
    call: (widths: number[], availablePx: number) => fitLabels(widths, availablePx, chipWidth),
    inputs: [[], same(3, 50), same(10, 40), same(13, 40), [400], [400, 50], [32.5, 41.25, 60]].flatMap((widths) => rooms.map((room) => [widths, room])),
  },
  'layout-labels': {
    call: (names: string[], labelColors: Record<string, string>, availablePx: number) => layoutLabels(names, labelColors, measure, 'sans-serif', availablePx),
    inputs: labels.flatMap((names) => colors.flatMap((labelColors) => rooms.map((room) => [names, labelColors, room]))),
  },
};
