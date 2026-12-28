/** What is asked, chosen and opened on the chat, on the whole graph and on its page. */
import type { Answers, Step, Walk } from '../../../../../../../scripts/port-walk';
import { answered, conversations, elsewhere, failed, opened, reading, searching, taskOf, turn } from '../../fixtures/record/chat-cases';
import type { Data } from '../../fixtures/record/fill';
import { progress, snapshot } from '../../fixtures/record/graph-data';
import { agent, fullIndex, projects } from '../../fixtures/record/panel-cases';

const MAP = 'css:canvas';
const KEBAB = 'css:[data-testid="conversation-titlebar"] [aria-label="Actions"]';
const TIP: Step = { wait: 500 };
const REST: Step = { wait: 600 };
const tip = (on: string): Step[] => [{ moveOn: on }, TIP];
const click = (...names: string[]): Step[] => names.map((name) => ({ click: `knowledge-graph-${name}` }));
const does = (...all: unknown[][]): Step => ({ set: { does: all } });
/** Main tells of the question that is asked. */
const says = (requestId: string, kind: string, more: Data = {}): Step => does(['answerStream', { requestId, kind, ...more }]);
const typeIn = (field: string, text: string): Step[] => [{ focus: `knowledge-graph-${field}` }, { type: text }];
const asks = (text: string): Step[] => [...typeIn('search-input', text), { key: 'Enter' }];
const follows = (text: string): Step[] => [...typeIn('chat-input', text), { key: 'Enter' }];
/** So far from the middle of the map lies the conversation that is wanted. */
const selectAt = (x: number, y: number): Step[] => [{ moveTo: [x, y], on: MAP, isFree: true }, { down: MAP, button: 0, at: [x, y] }, { up: true, on: MAP }, { wait: 400 }];

const PLACES = [[0.41, 0.5, 0.5], [0, 0, 0], [1, 1, 1], [0, 1, 0.5], [1, 0, 0.5], [0, 0.5, 1], [1, 0.5, 0]];
const map = conversations(7, {}, (at) => ({ x: PLACES[at][0], y: PLACES[at][1], z: PLACES[at][2] }));
/** The same conversations in another order, without the sixth. */
const rebuilt = {
  ...map, signature: 'rebuilt', nodes: map.nodes.slice(0, 6).reverse(),
  nodeNeighbors: map.nodes.slice(0, 6).map((_, at) => [{ index: (at + 1) % 6, similarity: 0.9 }, { index: (at + 2) % 6, similarity: 0.8 }]),
};
/** The same map, once its regions have better names. */
const named = { ...map, clusterings: map.clusterings.map((entry) => ({ ...entry, regions: entry.regions.map((region) => ({ ...region, label: `Now ${region.label}` })) })) };
const second = conversations(5, { signature: 'second' }, (at) => ({ docKey: `far-${at}`, sessionId: `far-session-${at}`, title: `Far ${at}`, taskId: `far-${at}` }));
const known = (projection: typeof map | null, given: Data = {}) => snapshot('p1', projection, { index: fullIndex(), ...given });

const rows = [0, 1, 2, 3, 4, 5].map((at) => taskOf(at, at === 3 ? { passage: { sessionId: 'session-3', turnUuid: 'u-3' } } as never : {}));
const answer = (text: string, given: Data = {}): Data => ({ ok: true, agentName: 'Agent claude', answer: text, rows, related: rows, handedCount: 6, promptTokens: 1, ...given });
const saysLater = (text: string, given: Data = {}, after = 400): Answers => ({ 'knowledgeGraph.answerFromGraph': { ok: answer(text, given), after } });
const boardOnly = taskOf(14, { key: 'old', taskId: 'task-old', title: 'Only on the board', docKeys: [] });

const OPEN = [['open', 'p1']];
const FIRST = {
  id: 'p1', name: 'First', path: '/projects/first', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0,
  last_opened: '2026-06-01T09:00:00.000Z', created_at: '2026-06-01T09:00:00.000Z',
};
const reads: Answers = { 'knowledgeGraph.graphSnapshot': { ok: known(map) }, 'knowledgeGraph.graphProjects': { ok: projects } };

/** The conversation of the fourth one on the map, for its window. Without this the window waits. */
const said: Answers = {
  'transcripts.get': { ok: {
    sessionId: 'session-3', taskId: 'task-3', taskTitle: 'Conversation 3', agentName: 'Agent claude', startedAt: '2026-06-01T09:00:00.000Z', sessionStatus: 'exited',
    source: 'live', sourcePath: '/mock/three.jsonl', degraded: false, revision: 1, archivedAgentName: null,
    sessions: [{ sessionId: 'session-3', agentName: 'Agent claude', startedAt: '2026-06-01T09:00:00.000Z', exitedAt: '2026-06-01T09:10:00.000Z', isolatedSwimlaneId: null, status: 'exited' }],
    entries: [
      { kind: 'user', uuid: 'u-1', ts: Date.UTC(2026, 5, 1, 9, 1), text: 'What fixed it?' },
      { kind: 'assistant', uuid: 'u-3', ts: Date.UTC(2026, 5, 1, 9, 2), blocks: [{ type: 'text', text: 'The relay pairs again.' }] },
    ],
  } },
  'sessions.getTaskRoute': { ok: [] },
};
const oneRow = (): Data => opened(map, { thread: [turn('t1', { text: 'It was #103.', rows: [rows[3]], related: [rows[3]] })] });

const chat = (name: string, props: Record<string, unknown>, steps: Step[]): Walk => ({ name: `chat ${name}`, draw: 'chat', width: 404, moves: true, props, steps });
/** `state.graph.graphOpen` stays away where the walk opens it, because only that hears main. */
const body = (name: string, state: Data, steps: Step[], more: Partial<Walk> = {}): Walk =>
  ({ name: `body ${name}`, draw: 'body', width: 1200, moves: true, props: { has: ['choose', 'reveal', 'settings'] }, state, steps: [{ wait: 1200 }, ...steps], ...more });
const page = (name: string, state: Data, steps: Step[], more: Partial<Walk> = {}): Walk =>
  ({ name: `page ${name}`, draw: 'page', width: 1200, moves: true, state, steps: [{ wait: 1200 }, ...steps], ...more });
const toOpen = (graph: Data = {}, given: Data = {}): Data => opened(map, { graphOpen: false, ...graph }, { does: OPEN, ...given });

export const chatWalks: Walk[] = [
  chat('answer', { thread: [answered], closed: ['task-1'] }, [
    ...tip('knowledge-graph-chat-end'), ...click('chat-ticket', 'chat-row'), { click: 'knowledge-graph-chat-row@1' }, ...typeIn('chat-input', '  And then? '), ...click('chat-send'),
    ...typeIn('chat-input', 'More'), { key: 'Enter' }, ...click('chat-end'),
  ]),
  chat('refused', { thread: [answered], asks: false }, [...follows('And then?'), ...typeIn('chat-input', '   '), { key: 'Enter' }]),
  chat('rows', { thread: [turn('a', { text: 'One.', rows, related: rows }), turn('b', { text: 'Two.', rows, related: rows })] }, [
    ...click('chat-rows-more', 'chat-rows-fewer', 'chat-rows-collapsed'), { scroll: ['knowledge-graph-chat-thread', 0] },
    { set: { thread: [turn('a', { text: 'One.', rows }), turn('b', { text: 'Two.', rows }), searching] } }, ...typeIn('chat-input', 'Too early'), { key: 'Enter' },
  ]),
  chat('failed', { thread: [answered, failed] }, [...click('chat-retry'), { set: { thread: [answered, turn('t9', { status: 'finding' })] } }, { set: { thread: [answered, reading] } }]),

  body('before a map', { graph: { graphOpen: true, projectId: 'p1' } }, [
    { set: { graph: { loaded: true, snapshot: null } } }, { set: { graph: { projects, snapshot: known(null) } } }, ...click('projects'), { key: 'Escape' },
    { set: { graph: { snapshot: known(null, { building: true, buildProgress: progress(1, 40) }) } } }, { set: { graph: { snapshot: known(null, { building: true, buildProgress: progress(1, 72) }) } } },
    { set: { graph: { projectId: 'p3', snapshot: { ...known(null, { building: true, buildProgress: progress(1, 10) }), projectId: 'p3' } } } },
    { set: { graph: { snapshot: known(null, { semanticAvailable: false }) } } }, { set: { graph: { projectId: 'p1', snapshot: known(map) } } }, REST,
  ]),
  body('asks', toOpen(), [
    ...typeIn('search-input', 'What fixed it?'), ...tip('knowledge-graph-ask'), { tabTo: 'knowledge-graph-ask' }, TIP, { key: 'Escape' }, { focus: 'knowledge-graph-search-input' }, { key: 'Enter' }, REST,
    says('id-2', 'set', { related: [rows[3], { ...rows[4], strength: 0.5 }], handedCount: 2 }), REST, says('id-2', 'search', { query: 'relay pairing', docKeys: ['doc-5', 'gone'] }), REST,
    says('id-2', 'tool', { name: 'search' }), says('id-2', 'text', { text: 'We dropped it because ' }), says('stale', 'text', { text: 'NOT THIS' }), says('id-2', 'text', { text: 'of **#103**' }), { wait: 2500 }, REST,
    says('id-2', 'text', { text: ' too late' }), ...click('chat-rows-more', 'chat-rows-fewer', 'chat-ticket'), { click: 'knowledge-graph-chat-row@3' }, { click: 'knowledge-graph-chat-row@3' },
    { answers: saysLater('Just #101.', { rows: [rows[1]], related: [rows[1], rows[2]] }) }, ...follows('Which cost the most?'), REST, ...click('chat-rows-collapsed'), REST, ...click('chat-end'), REST,
  ], { answers: { ...reads, ...saysLater('Mostly #100, then #103 and not #999.', {}, 3000) } }),
  body('answer of one conversation, of none and of elsewhere', opened(map), [
    ...asks('One?'), REST, { answers: saysLater('Nothing names a task.', { rows: [], related: [] }) }, ...follows('None?'), REST,
    { answers: saysLater('That was #114 and mobile#88.', { rows: [boardOnly, elsewhere], related: [] }) }, ...follows('Old ones?'), REST, { click: 'knowledge-graph-chat-row' }, { click: 'knowledge-graph-chat-row@1' },
    { click: 'knowledge-graph-chat-ticket' },
  ], { answers: saysLater('It was #103.', { rows: [rows[3]], related: rows }) }),
  body('in a window of its own', opened(map), [...asks('Old ones?'), REST, { click: 'knowledge-graph-chat-row' }, { click: 'knowledge-graph-chat-row@1' }], {
    props: {}, answers: saysLater('That was #114 and #101.', { rows: [boardOnly, rows[1]], related: [] }),
  }),
  body('fails', opened(map), [
    ...asks('Why?'), REST, { answers: { 'knowledgeGraph.answerFromGraph': { error: 'The host was busy' } } }, ...click('chat-retry'), REST, { answers: saysLater('It worked.') }, ...click('chat-retry'), REST,
  ], { answers: { 'knowledgeGraph.answerFromGraph': { ok: { ok: false, reason: 'It <timed> out.' }, after: 100 } } }),
  body('no agent is chosen', opened(map, {}, { config: { knowledgeGraph: { agent: null, model: null, sourceCode: false } } }), [
    ...typeIn('search-input', 'Kept'), ...tip('knowledge-graph-ask'), { key: 'Enter' }, { set: { config: { knowledgeGraph: { agent: 'claude', model: 'claude-opus-5-5' } }, agentList: [agent('claude', { supportsAnswerFromContext: false })] } }, { key: 'Enter' },
    { set: { agentList: [agent('claude', { found: false })] } }, { key: 'Enter' }, { set: { agentList: [agent('claude')] } }, { key: 'Enter' }, REST,
  ]),
  body('no agent and no settings', opened(map, {}, { config: { knowledgeGraph: { agent: null, model: null } } }), [...asks('Kept'), { type: '!' }, { key: 'Enter' }, { set: { config: { knowledgeGraph: { agent: 'claude', model: 'claude-opus-5-5' } } } }], { props: {} }),
  body('asked from elsewhere, and no agent is chosen', opened(map, { queuedQuestion: 'What of this?' }, { config: { knowledgeGraph: { agent: null, model: null } } }), [REST]),
  body('asked from elsewhere, with no agent and no settings', opened(map, { queuedQuestion: 'What of this?' }, { config: { knowledgeGraph: { agent: null, model: null } } }), [REST], { props: {} }),
  body('a conversation and its trail', opened(map), [
    ...selectAt(132, 4), { click: 'knowledge-graph-neighbor' }, { wait: 400 }, { click: 'knowledge-graph-neighbor@2' }, { wait: 400 }, ...click('detail-back', 'detail-back'), { wait: 400 },
    ...click('explore-from'), REST, ...click('explore-clear'), REST, ...click('explore-from'), REST, { set: { graph: { snapshot: known(rebuilt) } } }, REST, ...click('open-conversation', 'reset-view'), REST,
  ], { answers: { 'knowledgeGraph.taskSummary': { ok: 'What it did.' } } }),
  body('a conversation over a chat', opened(map, { thread: [turn('t1', { text: 'Of nothing.' })], followUpDraft: 'Not sent yet' }), [
    ...selectAt(124, -28), { click: 'knowledge-graph-neighbor' }, ...click('detail-back', 'detail-back'), REST, ...click('chat-end'), REST,
  ]),
  body('what is gone goes', opened(map), [
    ...selectAt(132, 4), { click: 'knowledge-graph-neighbor@5' }, { wait: 400 }, ...click('explore-from'), REST, { set: { graph: { snapshot: known(rebuilt) } } }, REST,
  ]),
  body('filters', opened(map), [
    { click: 'knowledge-graph-region-row' }, REST, ...asks('In this scope?'), REST, ...click('filter-outcome-done'), REST, ...click('chat-end', 'filter-outcome-any', 'regions-none'), REST, ...click('regions-all', 'filter-since-30d'), REST,
    ...click('filter-since-any'), REST, { click: 'text:Fine' }, REST, { click: 'knowledge-graph-region-row@1' }, REST, { set: { graph: { snapshot: known(rebuilt) } } }, REST,
    { choose: ['knowledge-graph-color-mode', 'cost'] }, { click: 'css:[data-testid="knowledge-graph-toggle-titles"] button:last-child' }, REST, ...click('index-toggle'), { key: 'Escape' }, ...click('index-toggle', 'index-settings'),
  ], { answers: saysLater('Of #101.', { rows: [rows[1]], related: [rows[1]] }) }),
  body('regions with other names', opened(map), [{ click: 'knowledge-graph-region-row@1' }, REST, { set: { graph: { snapshot: known(named) } } }, REST]),
  body('projects', toOpen(), [
    ...click('projects'), { answers: { 'knowledgeGraph.graphSnapshot': { ok: { ...known(null, { building: true, buildProgress: progress(1, 20) }), projectId: 'p3' } } } }, { click: 'knowledge-graph-projects-row@1' }, REST,
    { answers: { 'knowledgeGraph.graphSnapshot': { ok: { ...known(second), projectId: 'p3' } } } }, does(['graphChanged', 'p3']), REST, { key: 'Escape' },
    ...asks('Across both?'), REST, { click: 'knowledge-graph-chat-row@1' }, ...click('projects', 'projects-none'), REST,
  ], { answers: { ...reads, ...saysLater('Of #101 and mobile#88.', { rows: [rows[1], { ...elsewhere, projectId: 'p3', docKeys: ['far-1'] }], related: [] }) } }),
  body('a small one', opened(map), [
    ...selectAt(204, -48), { scroll: ['knowledge-graph-controls', 400] }, ...click('index-toggle'), { scroll: ['knowledge-graph-controls', 200] }, { scroll: ['knowledge-graph-controls', 0] },
  ], { width: 900, props: { has: [], height: 491 } }),
  body('a small first build', opened(null, { snapshot: known(null, { building: true, buildProgress: progress(1, 41) }) }), [], { width: 900, props: { has: ['settings'], height: 491 } }),

  page('opens and closes', toOpen(), [
    ...tip('knowledge-graph-camera-toggle'), { key: 'Escape' }, { key: 'Escape' }, REST, does(['open', 'p1']), REST, { set: { settingsOpen: true } }, { key: 'Escape' }, { set: { settingsOpen: false } },
    { set: { config: { statusBarVisible: false } } }, { key: 'Escape' },
  ], { answers: reads }),
  page('a conversation over the map', opened(map, { thread: [turn('t1', { text: 'It was #103.', rows: [rows[3]], related: [rows[3]] })] }), [
    ...click('chat-row'), REST, ...click('chat-ticket'), REST, { key: 'Escape' }, REST, { key: 'Escape' },
  ]),
  page('a conversation of the map', opened(map), [...selectAt(132, 8), ...click('open-conversation'), REST, ...click('open-conversation'), { key: 'Escape' }, REST, { key: 'Escape' }]),
  page('beside a conversation', opened(map, { thread: [turn('t1', { text: 'It was #103.', rows: [rows[3]], related: [rows[3]] })] }), [...click('chat-row'), REST, { press: MAP }, { click: MAP }, REST]),
  page('the task of a conversation', oneRow(), [...click('chat-row'), REST, ...tip('conversation-open-task-button'), { click: 'conversation-open-task-button' }, REST], { answers: said }),
  page('the task of a conversation, from its menu', oneRow(), [
    ...click('chat-row'), REST, { click: KEBAB }, TIP, { click: 'conversation-open-task' }, REST, does(['open', 'p1']), REST,
  ], { answers: { ...reads, ...said } }),
  page('to the board', opened(map, { thread: [turn('t1', { text: 'Old.', rows: [boardOnly] })] }, { project: FIRST }), click('chat-row')),
  page('to the board of another project', opened(map, { thread: [turn('t1', { text: 'Old.', rows: [{ ...boardOnly, projectId: 'p9' }] })] }, { project: FIRST }), click('chat-row')),
  page('to a project that does not open', opened(map, { thread: [turn('t1', { text: 'Old.', rows: [{ ...boardOnly, projectId: 'p9' }] })] }, { project: FIRST }), [
    ...click('chat-row'), REST,
  ], { answers: { 'projects.open': { error: 'It is gone' } } }),
  page('settings', opened(map, {}, { config: { knowledgeGraph: { agent: null, model: null } } }), [...asks('Kept'), { set: { settingsOpen: false } }, ...click('index-toggle', 'index-settings')]),
  page('in a window of its own', opened(map), [{ click: 'css:[data-testid="surface-header-knowledge-graph"] button' }]),
  page('asked from elsewhere', opened(map, { graphOpen: false }, { does: [['askInGraph', '  What of this? ', 'p1']] }), [
    does(['askInGraph', 'And this?', 'p1']), says('id-2', 'text', { text: 'Reading' }), { wait: 2000 }, { wait: 2000 }, REST, does(['close']), does(['open', 'p1']), REST,
  ], { answers: { ...reads, ...saysLater('Of #100.', { rows: [rows[0]], related: [rows[0]] }, 2000) } }),
  page('closed while it answers', toOpen(), [...asks('Slow?'), does(['close']), { wait: 2000 }, does(['open', 'p1']), REST], { answers: { ...reads, ...saysLater('Late.', {}, 2000) } }),
  page('first map', opened(null, { graphOpen: false, snapshot: null, loaded: false }, { does: OPEN }), [
    does(['graphBuildProgress', 'p1', progress(1, 45)]), does(['graphBuildProgress', 'p1', progress(1, 30)]), does(['graphBuildProgress', 'p9', progress(1, 90)]),
    { answers: { 'knowledgeGraph.graphSnapshot': { ok: known(map) } } }, does(['graphChanged', 'p9']), does(['graphChanged', 'p1']), REST,
    { answers: { 'knowledgeGraph.graphSnapshot': { ok: known(map, { semanticAvailable: false }) } } }, does(['configChanged']), REST,
  ], { answers: { 'knowledgeGraph.graphSnapshot': { ok: known(null) }, 'knowledgeGraph.graphProjects': { ok: projects }, 'knowledgeGraph.refreshGraph': { ok: progress(1, 5) } } }),
];
