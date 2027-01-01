// The terminals of the bottom panel and the bar under one: their plain functions, and what its components draw for the scenarios in `record/`.
import { asPieces, draw } from './record/draw';
import type { Scenario } from './record/draw';
import monitor from './record/monitor';
import { cards, monitors } from './record/monitor-screens';
import pillProvenance from './record/pill-provenance';
import { NOW, PRICED, TOOLS, bars, parts, pickers, popovers, tables } from './record/scenarios';
import shellNames from './record/shell-names';
import { EVENTS, logs, panels, shells, tabs } from './record/terminals';
import { compareRows, formatToolDuration } from '../../../../../../src/renderer/components/shared/ByToolTable';
import { EVENT_RENDERERS, isRenderableEventType } from '../../../../../../src/renderer/components/terminal/ActivityLog';
import { resolveContextBarFold } from '../../../../../../src/renderer/components/terminal/context-bar-fold';
import { formatResetMoment, formatResetTime } from '../../../../../../src/renderer/components/terminal/rate-limit-meter';
import { EventType } from '../../../../../../src/shared/types';
import type { PerToolStat, SessionEvent } from '../../../../../../src/shared/types';

const now = new Date(NOW).toISOString();
const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const away = [
  -DAY, -1, 0, 1, 400, SECOND, 59_999, MINUTE, 90_500, HOUR - 1, HOUR, HOUR + MINUTE, DAY - 1, DAY, DAY + 1, DAY + HOUR, 3 * DAY - 1, 3 * DAY, 8 * DAY + 5 * HOUR, 400 * DAY,
].map((milliseconds) => (NOW + milliseconds) / 1000);

/** The widths of `tests/unit/context-bar-fold.test.ts`. */
const ITEMS = Object.entries({
  shell: 93, agent: 87, version: 56, 'rate-limits': 164, cost: 54, 'tool-calls': 62, tokens: 109, 'context-fraction': 78, context: 80, elapsed: 81,
}).map(([id, width]) => ({ id, width }));
const FIXED = 142;
const MORE = 38;
const fold = (available: number, more: object = {}) => [{ available, fixedWidth: FIXED, items: ITEMS, moreWidth: MORE, ...more }];
const COMFORT = { 'rate-limits': 40, context: 40 };
const whole = FIXED + ITEMS.reduce((total, { width }) => total + width, 0);
const widths = [
  1200, 1050, 1005, 950, 880, 800, 700, 600, 560, 550, 520, 511, 510, 450, 400, 350, 300, 250, 200, 150, 100, 0,
  whole - 1, whole, whole + 1, whole - 93 + MORE - 1, whole - 93 + MORE,
];

const sorted = (rows: PerToolStat[], key: string, direction: string) => (
  rows.slice().sort((left, right) => compareRows(left, right, { key, direction } as never)).map((row) => row.toolName)
);
const KEYS = ['tool', 'calls', 'time', 'avg', 'tokens', 'cost', 'inputTokens', 'outputTokens'];
const named = ['zeta', 'Alpha', 'alpha', 'École', 'ecole', 'mcp__a__b', 'mcp_a', 'MCP', '_x', 'x-1', 'x1', 'x10', 'x2', 'Zeta'].map((toolName) => (
  { toolName, callCount: 1, totalDurationMs: 0, interruptedCount: 0 }
));
const drawing = (scenarios: Scenario[]) => ({ call: draw, inputs: scenarios.map((scenario) => [scenario]), now });

/** Each line of the log. A drawn log has none, since it measures its place first. */
const line = (event: SessionEvent, showLabel: boolean) => (
  EVENT_RENDERERS[event.type] ? asPieces(EVENT_RENDERERS[event.type]!({ ts: event.ts, label: 'fix-it', colorClass: 'text-blue-400', showLabel }, event) as never) : null
);

export default {
  ...monitor,
  'renderable-event': { call: isRenderableEventType, inputs: [...Object.values(EventType), 'mystery', 'toString', ''].map((type) => [type]) },
  'draw-event-lines': { call: line, inputs: EVENTS.flatMap((event) => [false, true].map((showLabel) => [event, showLabel])), now },
  'draw-monitor-cards': drawing(cards),
  'draw-monitor': drawing(monitors),
  'draw-panels': drawing(panels),
  'draw-terminals': drawing([...tabs, ...shells, ...logs]),
  'context-bar-fold': {
    call: (input: Parameters<typeof resolveContextBarFold>[0]) => [...resolveContextBarFold(input)].sort(),
    inputs: [
      ...widths.flatMap((available) => [fold(available), fold(available, { meterComfort: COMFORT })]),
      fold(800, { items: ITEMS.filter(({ id }) => id !== 'shell') }), fold(100, { items: [] }), fold(300, { items: ITEMS.slice().reverse() }),
    ],
  },
  'tool-duration': {
    call: formatToolDuration,
    inputs: [0, 0.4, 0.5, 999.4, 999.5, 1000, 1050, 1150, 1250, 1349, 1350, 9950, 59_940, 59_950, 59_999, 60_000, 3_661_000].map((value) => [value]),
  },
  'tool-order': {
    call: sorted,
    inputs: [TOOLS, PRICED, named].flatMap((rows) => KEYS.flatMap((key) => ['asc', 'desc'].map((direction) => [rows, key, direction]))),
  },
  'reset-time': { call: formatResetTime, inputs: [[0], [-5], ...away.map((seconds) => [seconds])], now },
  'reset-moment': { call: formatResetMoment, inputs: away.map((seconds) => [seconds, NOW]) },
  'draw-bars': drawing(bars),
  'draw-tables': drawing(tables),
  'draw-popovers': drawing(popovers),
  'draw-pickers': drawing(pickers),
  'draw-parts': drawing(parts),
  ...pillProvenance,
  ...shellNames,
};
