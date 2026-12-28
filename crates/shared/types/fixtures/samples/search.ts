import type { SearchHit, SearchHitKind, SearchRequest } from '../../../../../src/shared/types';

export const samples = {
  SearchRequest: [
    { query: 'text 4', scope: 'all', currentProjectId: 'text 5', mode: 'smart' },
    { query: 'text 6', scope: 'current', currentProjectId: 'text 7' },
  ] satisfies SearchRequest[],
  SearchHit: [
    { kind: 'task', projectId: 'text 8', projectName: 'text 9', snippet: 'text 0', matchStart: 1.5, matchEnd: 1.5, taskId: 'text 1', displayId: 1.5, taskTitle: 'text 2', archived: true, snippetField: 'description' },
    { kind: 'task', projectId: 'text 3', projectName: 'text 4', snippet: 'text 5', matchStart: 0, matchEnd: 0, taskId: 'text 6', displayId: 0, taskTitle: 'text 7', archived: false, snippetField: 'title' },
    { kind: 'backlog', projectId: 'text 8', projectName: 'text 9', snippet: 'text 0', matchStart: 1.5, matchEnd: 1.5, backlogId: 'text 1', backlogTitle: 'text 2', snippetField: 'description' },
    { kind: 'backlog', projectId: 'text 3', projectName: 'text 4', snippet: 'text 5', matchStart: 0, matchEnd: 0, backlogId: 'text 6', backlogTitle: 'text 7', snippetField: 'title' },
    { kind: 'session_event', projectId: 'text 8', projectName: 'text 9', snippet: 'text 0', matchStart: 1.5, matchEnd: 1.5, taskId: 'text 1', taskTitle: 'text 2', sessionId: 'text 3', agentName: 'text 4', eventTs: 1.5, eventKey: 'text 5', eventType: 'text 6' },
    { kind: 'session_event', projectId: 'text 7', projectName: 'text 8', snippet: 'text 9', matchStart: 0, matchEnd: 0, taskId: 'text 0', taskTitle: 'text 1', sessionId: 'text 2', agentName: 'text 3', eventTs: 0, eventKey: 'text 4', eventType: 'text 5' },
    { kind: 'project', projectId: 'text 6', projectName: 'text 7', snippet: 'text 8', matchStart: 1.5, matchEnd: 1.5, projectPath: 'text 9', location: 'local' },
    { kind: 'project', projectId: 'text 0', projectName: 'text 1', snippet: 'text 2', matchStart: 0, matchEnd: 0, projectPath: 'text 3', location: 'host' },
    { kind: 'conversation', projectId: 'text 4', projectName: 'text 5', snippet: 'text 6', matchStart: 1.5, matchEnd: 1.5, taskId: 'text 7', taskTitle: 'text 8', sessionId: 'text 9', agentName: 'text 0', chunkId: 1.5, turnUuid: 'text 1', turnKind: 'text 2', turnTs: 1.5, score: 1.5, matchKind: 'hybrid', sessionActive: true, matchCount: 1.5 },
    { kind: 'conversation', projectId: 'text 3', projectName: 'text 4', snippet: 'text 5', matchStart: 0, matchEnd: 0, taskId: null, taskTitle: 'text 6', sessionId: 'text 7', agentName: 'text 8', chunkId: 0, turnUuid: null, turnKind: 'text 9', turnTs: null, score: 0, matchKind: 'lexical', sessionActive: false, matchCount: 0 },
  ] satisfies SearchHit[],
};

export const values = {
  SearchRequestScope: Object.keys({ current: true, all: true } satisfies Record<NonNullable<SearchRequest['scope']>, true>),
  SearchRequestMode: Object.keys({ keyword: true, smart: true } satisfies Record<NonNullable<SearchRequest['mode']>, true>),
  SearchHitTaskSnippetField: Object.keys({ title: true, description: true } satisfies Record<NonNullable<Extract<SearchHit, { "kind": 'task' }>['snippetField']>, true>),
  SearchHitBacklogSnippetField: Object.keys({ title: true, description: true } satisfies Record<NonNullable<Extract<SearchHit, { "kind": 'backlog' }>['snippetField']>, true>),
  SearchHitConversationMatchKind: Object.keys({ lexical: true, semantic: true, hybrid: true } satisfies Record<NonNullable<Extract<SearchHit, { "kind": 'conversation' }>['matchKind']>, true>),
  SearchHitKind: Object.keys({ task: true, backlog: true, session_event: true, project: true, conversation: true } satisfies Record<SearchHitKind, true>),
};
