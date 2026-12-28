// What a click or a box on a board picks: `src/main/artifacts/local/board-pick-script.ts`.
import { checkedPickRequest, isPicked, pickScript } from '../../../../src/main/artifacts/local/board-pick-script';

const BOARD = 'http://127.0.0.1:4321/a/board.html';
const RECT = { x: 10, y: 20, width: 80, height: 32 };
const LONGEST = 500 * 12;

const REQUESTS: unknown[][] = [
  [7, BOARD, 15, 25],
  [7, BOARD, 15.5, -25],
  [7, BOARD, 15, 25, null, null],
  [7, BOARD, 10, 10, 200, 100],
  [7, BOARD, 10, 10, 0.5, 0.25],
  [0, '', 0, 0],
  [-3, BOARD, 1, 1],
  [7.5, BOARD, 1, 1],
  ['7', BOARD, 1, 1],
  [null, BOARD, 1, 1],
  [],
  [7],
  [7, null, 1, 1],
  [7, BOARD, null, 1],
  [7, BOARD, 1, '1'],
  [7, BOARD, 1],
  [7, BOARD, 10, 10, 200],
  [7, BOARD, 10, 10, 200, null],
  [7, BOARD, 10, 10, null, 100],
  [7, BOARD, 10, 10, 0, 100],
  [7, BOARD, 10, 10, 200, -1],
  [7, BOARD, 10, 10, '200', 100],
  [7, BOARD, 10, 10, 0, 0],
];

const ANSWERS: unknown[] = [
  { selector: 'button.buy', text: 'Buy now', rect: RECT },
  { selector: 'button.buy', text: '', rect: { x: -1.5, y: 0, width: 0, height: 0 } },
  { selector: 'a', text: 'x', rect: RECT, more: true },
  { selector: '', text: 'x', rect: RECT },
  { selector: 'a'.repeat(LONGEST), text: 'x', rect: RECT },
  { selector: 'a'.repeat(LONGEST + 1), text: 'x', rect: RECT },
  { selector: '\u{1F600}'.repeat(LONGEST / 2), text: 'x', rect: RECT },
  { selector: '\u{1F600}'.repeat(LONGEST / 2) + 'a', text: 'x', rect: RECT },
  { selector: 5, text: 'x', rect: RECT },
  { selector: 'a', rect: RECT },
  { selector: 'a', text: 'x' },
  { selector: 'a', text: 'x', rect: null },
  { selector: 'a', text: 'x', rect: { ...RECT, height: null } },
  { selector: 'a', text: 'x', rect: { x: 1, y: 2, width: 3 } },
  { selector: 'a', text: 'x', rect: [1, 2, 3, 4] },
  [],
  'button',
  5,
  null,
];

export const pickCases = {
  'pick-requests': { call: checkedPickRequest as (...values: unknown[]) => unknown, inputs: REQUESTS },
  'pick-answers': { call: (value: unknown) => isPicked(value), inputs: ANSWERS.map((answer) => [answer]) },
  'pick-scripts': {
    call: pickScript,
    inputs: [
      [15, 25, null],
      [15.25, -3, null],
      [1e21, 1e-7, null],
      [10, 20, { width: 200, height: 100 }],
      [0.1, 0.7, { width: 0.2, height: 0.1 }],
    ],
  },
};
