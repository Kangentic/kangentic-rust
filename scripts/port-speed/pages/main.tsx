/**
 * The original's screens for `node scripts/port-speed-pages.mjs`, which `measure.js` fills, draws and changes through
 * `window.speed`. `crates/port-tools/speed-pages/src/main.rs` is the port's side, with the same screens in the same frames.
 */
import { useState, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../src/renderer/index.css';
import { DataTable, type DataTableColumn } from '../../../src/renderer/components/DataTable';
import { MarkdownRenderer } from '../../../src/renderer/components/MarkdownRenderer';
import { KanbanBoard } from '../../../src/renderer/components/board/KanbanBoard';
import { ConversationView } from '../../../src/renderer/components/conversation/ConversationView';
import { activateLocale } from '../../../src/renderer/i18n';
import { useBacklogStore } from '../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../src/renderer/stores/session-store';
import { useWorkflowStore } from '../../../src/renderer/stores/workflow-store';
import { deepMergeConfig } from '../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG, type Session, type TranscriptEntry } from '../../../src/shared/types';
import { NOW } from './inputs.mjs';

const RealDate = Date;
globalThis.Date = class extends RealDate {
  constructor(...given: unknown[]) {
    super(...((given.length > 0 ? given : [NOW]) as [number]));
  }

  static now() {
    return NOW;
  }
} as DateConstructor;

interface Row { id: string; name: string; amount: number | null }
type Fields = Record<string, unknown>;
interface Kept { getInitialState(): object; setState(state: object, replace?: boolean): void }

/** Nothing outside answers, as in the port's page. */
for (const area of Object.values(window.electronAPI as unknown as Record<string, Record<string, unknown>>)) {
  if (typeof area !== 'object' || area === null) continue;
  for (const [method, does] of Object.entries(area)) if (typeof does === 'function' && !method.startsWith('on')) area[method] = () => new Promise(() => {});
}

const stores = { backlog: useBacklogStore, board: useBoardStore, projects: useProjectStore, session: useSessionStore, workflows: useWorkflowStore } as unknown as Record<string, Kept>;

function fillBoard(state: Record<string, Fields>) {
  for (const [name, store] of Object.entries(stores)) {
    const initial = store.getInitialState() as Fields;
    store.setState(initial, true);
    store.setState(Object.fromEntries(Object.entries(state[name] ?? {}).map(([field, value]) => [field, initial[field] instanceof Set ? new Set(value as unknown[]) : value])));
  }
  const { sessions } = state.session as { sessions: Session[] };
  stores.session.setState({ _sessionByTaskId: new Map(sessions.map((session) => [session.taskId, session])) });
  const config = deepMergeConfig(DEFAULT_CONFIG, state.config.config as never);
  useConfigStore.setState({ config, globalConfig: config, configLoaded: true, agentList: state.config.agentList as never });
}

const COLUMNS: DataTableColumn<Row>[] = [
  { key: 'name', label: 'Name', width: 'w-[60%]', sortValue: (row) => row.name, render: (row) => row.name },
  { key: 'amount', label: 'Amount', align: 'right', sortValue: (row) => row.amount, render: (row) => (row.amount === null ? '-' : String(row.amount)) },
];
const DRAWS: Record<string, (given: never) => ReactNode> = {
  board: () => <div data-drawn="true" style={{ width: '1600px', height: '900px' }}><KanbanBoard /></div>,
  table: (rows: Row[]) => (
    <div data-drawn="true">
      <div style={{ height: '800px', overflowY: 'auto', display: 'flex', flexDirection: 'column' }}>
        <DataTable columns={COLUMNS} data={rows} rowKey={(row) => row.id} defaultSortKey="name" rowTestId="row" virtualized />
      </div>
    </div>
  ),
  markdown: (texts: string[]) => <div data-drawn="true">{texts.map((text, index) => <div key={index} data-text="true"><MarkdownRenderer content={text} /></div>)}</div>,
  conversation: (turns: TranscriptEntry[]) => (
    <div data-drawn="true">
      <div style={{ width: '900px', height: '800px', display: 'flex', flexDirection: 'column' }}>
        <ConversationView entries={turns} degraded={false} source="live" agentName="Claude Code" onConsumedScroll={() => {}} autoFollowNewMessages initialPosition={{ kind: 'bottom' }} isFocused />
      </div>
    </div>
  ),
};

let prepared: { kind: string; given: unknown; later: TranscriptEntry[] } = { kind: '', given: null, later: [] };

function Speed() {
  const [shown, setShown] = useState<{ kind: string; given: unknown } | null>(null);
  Object.assign(window, {
    speed: {
      prepare: (kind: string, text: string) => {
        const given = JSON.parse(text) as unknown;
        const later = kind === 'conversation' ? (given as TranscriptEntry[]).splice(-1) : [];
        if (kind === 'board') fillBoard(given as Record<string, Fields>);
        prepared = { kind, given, later };
      },
      draw: () => flushSync(() => setShown(prepared)),
      change: (how: string) => flushSync(() => {
        if (prepared.kind === 'conversation') setShown({ ...prepared, given: [...(prepared.given as TranscriptEntry[]), ...prepared.later] });
        else if (how === 'title') useBoardStore.setState(({ tasks }) => ({ tasks: tasks.map((task, index) => (index === Math.floor(tasks.length / 2) ? { ...task, title: `${task.title}, again` } : task)) }));
        else if (how === 'activity') useSessionStore.setState(({ sessions, sessionActivity }) => ({ sessionActivity: { ...sessionActivity, [sessions[3].id]: sessionActivity[sessions[3].id] === 'thinking' ? 'idle' : 'thinking' } }));
        else useBoardStore.setState({ boardSearchQuery: how.replace('search ', '') });
      }),
      clear: () => flushSync(() => setShown(null)),
    },
  });
  return <main data-speed="true">{shown && DRAWS[shown.kind](shown.given as never)}</main>;
}

document.documentElement.className = 'theme-night';
await activateLocale('en');
createRoot(document.getElementById('root')!).render(<I18nProvider i18n={i18n}><Speed /></I18nProvider>);
