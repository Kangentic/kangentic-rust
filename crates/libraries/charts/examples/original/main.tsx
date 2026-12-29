/** Recharts with the data, the styles and the options of our example page, to ask it what it does. The options are the app's. */
import { memo, useCallback, useMemo, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Area, AreaChart, Bar, BarChart, CartesianGrid, Cell, matchByDataKey, Pie, PieChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts';
import known from '../cases.json';

const STYLES = `
html, body { height: 100%; margin: 0; font: 14px sans-serif; }
#tools { position: absolute; top: 400px; left: 0; font-size: 9px; }
#tools button { font-size: 9px; padding: 0; }
#frame { position: absolute; top: 60px; left: 80px; }
.tip { padding: 6px 10px; border: 1px solid gray; font-size: 12px; background: Canvas; white-space: nowrap; }
`;

interface State { count?: number; scale?: number; values?: number[][]; first?: number; labels?: string[] }
type Writing = 'plain' | 'cost' | 'percent' | 'small';
interface Case {
  name: string; chart: string; width: number; height: number; states: State[]; step?: string; write?: string; series?: number; range?: number[];
}
/** `amounts` and not `values`, because Recharts gives a bar each field that is also the name of an SVG attribute. */
interface Row { x: number; label: string; id: string; amounts: number[] }

const HOUR = 3_600_000;
const START = Date.UTC(2026, 5, 1);
const COLORS = ['teal', 'orange', 'purple', 'olive', 'navy'];

/** Numbers that look random and are the same on every run. */
const noise = (index: number, scale: number) => Math.round(((index * 7919 + 104729) % 1000) * scale) / 1000;
const two = (value: number) => String(value).padStart(2, '0');

function time(x: number, step?: string): string {
  const minutes = Math.floor((x - START) / 60_000);
  const hours = Math.floor(minutes / 60);
  return step === 'day' ? `Jun ${Math.floor(hours / 24) + 1}` : `${two(hours % 24)}:${two(minutes % 60)}`;
}

function write(kind: Writing, value: number): string {
  switch (kind) {
    case 'plain': return String(value);
    case 'cost': return `$${value.toFixed(2)}`;
    case 'percent': return `${Math.round(value * 1000) / 10}%`;
    case 'small': return `${Math.round(value * 1e8)}`;
  }
}

function rowsOf(example: Case, state: State): Row[] {
  const parts = example.series ?? 1;
  const count = state.values?.length ?? state.count ?? 0;
  return Array.from({ length: count }, (_, index) => {
    const place = index + (state.first ?? 0);
    const x = START + place * (example.step === 'day' ? 24 * HOUR : HOUR);
    const made = Array.from({ length: parts }, (_none, part) => (parts > 1 && (place + part) % 4 === 3 ? 0 : noise(place * 3 + part, state.scale ?? 0)));
    return { x, label: state.labels?.[index] ?? time(x, example.step), id: `part ${place}`, amounts: state.values?.[index] ?? made };
  });
}

const Tip = ({ title, lines }: { title: string; lines: string[] }) => (
  <div className="tip">
    <div>{title}</div>
    {lines.map((line, index) => <div key={index}>{line}</div>)}
  </div>
);

interface TipProps { active?: boolean; payload?: readonly { payload?: unknown }[] }
/** Draws the tooltip of what is pointed at, as the app does. */
const tipOf = (draw: (row: Row) => { title: string; lines: string[] }) => ({ active, payload }: TipProps) => {
  if (!active || !payload || payload.length === 0) return null;
  const { title, lines } = draw(payload[0].payload as Row);
  return lines.length === 0 ? null : <Tip title={title} lines={lines} />;
};

interface ChartProps { example: Case; rows: Row[]; moves: boolean; lit: boolean; onOpen: (index: number) => void }

const LABELS = { fill: 'gray', fontSize: 11 };
const MOTION = { animationDuration: 250, animationEasing: 'ease-out' } as const;
const SMOOTH = { dataKey: 'amounts[0]', type: 'monotone', dot: false, animationMatchBy: matchByDataKey('x'), ...MOTION } as const;

function Bars({ example, rows, moves, onOpen }: ChartProps) {
  const count = example.series ?? 1;
  const text = (value: number) => write((example.write ?? 'plain') as Writing, value);
  return (
    <BarChart data={rows} margin={{ top: 6, right: 8, bottom: 0, left: 0 }} barCategoryGap="12%" onClick={(state) => onOpen(Number(state?.activeIndex))}>
      <CartesianGrid stroke="silver" strokeWidth={1} vertical={false} />
      <XAxis dataKey="label" tick={LABELS} tickLine={false} axisLine={{ stroke: 'silver' }} interval="preserveStartEnd" minTickGap={24} />
      <YAxis width={52} tickFormatter={text} tick={LABELS} tickLine={false} axisLine={false} allowDecimals={false} />
      <Tooltip
        cursor={{ fill: 'silver', fillOpacity: 0.35 }} isAnimationActive={false} wrapperStyle={{ zIndex: 10 }}
        content={tipOf(({ label, amounts }) => ({ title: label, lines: amounts.filter((value) => value > 0).map(text) }))}
      />
      {Array.from({ length: count }, (_, part) => (
        <Bar
          key={part} dataKey={`amounts[${part}]`} stackId="stack" fill={COLORS[part]} stroke="white" strokeWidth={count > 1 ? 1 : 0} radius={count > 1 ? 0 : [4, 4, 0, 0]}
          maxBarSize={28} isAnimationActive={moves} animationMatchBy={matchByDataKey('x')} {...MOTION}
        />
      ))}
    </BarChart>
  );
}

function Line({ example, rows, moves, onOpen }: ChartProps) {
  const text = (value: number) => write((example.write ?? 'plain') as Writing, value);
  const range = example.range as [number, number] | undefined;
  return (
    <AreaChart data={rows} margin={{ top: 6, right: 8, bottom: 0, left: 0 }} onClick={(state) => onOpen(Number(state?.activeIndex))}>
      <CartesianGrid stroke="silver" strokeWidth={1} vertical={false} />
      <XAxis
        dataKey="x" type="number" domain={['dataMin', 'dataMax']} scale="linear" tickFormatter={(x: number) => time(x, example.step)} tick={LABELS} tickLine={false}
        axisLine={{ stroke: 'silver' }} minTickGap={48}
      />
      <YAxis width={52} tickFormatter={text} tick={LABELS} tickLine={false} axisLine={false} allowDecimals={range !== undefined} domain={range} allowDataOverflow={range !== undefined} />
      <Tooltip
        cursor={{ stroke: 'gray', strokeWidth: 1 }} isAnimationActive={false} wrapperStyle={{ zIndex: 10 }}
        content={tipOf(({ x, amounts }) => ({ title: time(x, example.step), lines: [text(amounts[0])] }))}
      />
      <Area {...SMOOTH} stroke="teal" strokeWidth={2} fill="teal" fillOpacity={0.14} activeDot={{ r: 3, stroke: 'white', strokeWidth: 2 }} isAnimationActive={moves} />
    </AreaChart>
  );
}

const Bare = ({ rows, moves }: ChartProps) => (
  <AreaChart data={rows} margin={{ top: 2, right: 0, bottom: 0, left: 0 }}>
    <Area {...SMOOTH} stroke="teal" strokeWidth={1.5} fill="teal" fillOpacity={0.12} isAnimationActive={moves} />
  </AreaChart>
);

const Ring = ({ rows, moves, lit }: ChartProps) => (
  <PieChart margin={{ top: 0, right: 0, bottom: 0, left: 0 }}>
    <Tooltip isAnimationActive={false} wrapperStyle={{ zIndex: 10 }} content={tipOf(({ id, amounts }) => ({ title: id, lines: [String(amounts[0])] }))} />
    <Pie
      data={rows.map(({ id, amounts }) => ({ id, amounts }))} dataKey="amounts[0]" nameKey="id" innerRadius="68%" outerRadius="94%" paddingAngle={1} stroke="white" strokeWidth={2} isAnimationActive={moves}
      animationMatchBy={matchByDataKey('id')} {...MOTION}
    >
      {rows.map(({ id }, index) => <Cell key={id} fill={COLORS[index]} fillOpacity={lit && index !== 1 ? 0.35 : 1} />)}
    </Pie>
  </PieChart>
);

/** The app draws a chart again only when it gets something else. */
const CHARTS: Record<string, ReturnType<typeof memo<typeof Bare>>> = { bars: memo(Bars), line: memo(Line), bare: memo(Bare), ring: memo(Ring) };

function Page() {
  const [chosen, setChosen] = useState<number | null>(null);
  const [at, setAt] = useState(0);
  const [moves, setMoves] = useState(false);
  const [lit, setLit] = useState(false);
  const [opened, setOpened] = useState<number[]>([]);
  const cases = known as Case[];
  const example = chosen === null ? undefined : cases[chosen];
  const rows = useMemo(() => (example ? rowsOf(example, example.states[at]) : []), [example, at]);
  const onOpen = useCallback((index: number) => setOpened((before) => [...before, index]), []);
  const Chart = CHARTS[example?.chart ?? 'bars'];
  return (
    <>
      <div id="tools">
        {cases.map(({ name }, index) => (
          <button key={name} onClick={() => { setChosen(index); setAt(0); setOpened([]); }}>{name}</button>
        ))}
        <button id="none" onClick={() => setChosen(null)}>no chart</button>
        <button id="next" onClick={() => setAt(at + 1)}>next values</button>
        <button id="moves" onClick={() => setMoves(!moves)}>{moves ? 'it moves' : 'it does not move'}</button>
        <button id="lit" onClick={() => setLit(!lit)}>{lit ? 'one is lit' : 'none is lit'}</button>
      </div>
      <output id="opened">{opened.join(' ')}</output>
      {example && (
        <div id="frame" key={example.name} style={{ width: example.width, height: example.height }}>
          <ResponsiveContainer width="100%" height="100%">
            <Chart example={example} rows={rows} moves={moves} lit={lit} onOpen={onOpen} />
          </ResponsiveContainer>
        </div>
      )}
    </>
  );
}

const main = document.getElementById('main');
if (!main) throw new Error('the page has no #main');
createRoot(main).render(<><style>{STYLES}</style><Page /></>);
document.documentElement.dataset.started = 'yes';
