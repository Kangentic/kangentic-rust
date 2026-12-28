import type { DevSeedArtifactsResult, DevSeedGitChangesResult, DevSeedKnowledgeGraphDemoPlan, DevSeedKnowledgeGraphDemoResult, DevSeedKnowledgeGraphRealResult, DevSeedKnowledgeGraphRealUnavailable, DevSeedKnowledgeGraphResult, DevSeedLargeConversationResult, DevSeedUsageDataResult } from '../../../../../src/shared/types';

export const samples = {
  DevSeedGitChangesResult: [
    { repos: 1.5, dir: 'text 8', commits: 1.5, committed: 1.5, staged: 1.5, working: 1.5 },
    { repos: 0, dir: 'text 9', commits: 0, committed: 0, staged: 0, working: 0 },
  ] satisfies DevSeedGitChangesResult[],
  DevSeedKnowledgeGraphResult: [
    { documents: 1.5, chunks: 1.5, pendingChunks: 1.5, clusters: 1.5, tasks: 1.5, dimensions: 1.5, modelTag: 'text 0' },
    { documents: 0, chunks: 0, pendingChunks: 0, clusters: 0, tasks: 0, dimensions: 0, modelTag: 'text 1' },
  ] satisfies DevSeedKnowledgeGraphResult[],
  DevSeedKnowledgeGraphRealResult: [
    { sourceProject: 'text 2', documents: 1.5, chunks: 1.5, tasks: 1.5, dimensions: 1.5, modelTag: 'text 3', pendingChunks: 1.5 },
    { sourceProject: 'text 4', documents: 0, chunks: 0, tasks: 0, dimensions: 0, modelTag: 'text 5', pendingChunks: 0 },
  ] satisfies DevSeedKnowledgeGraphRealResult[],
  DevSeedKnowledgeGraphRealUnavailable: [
    { unavailable: 'text 6' },
    { unavailable: 'text 7' },
  ] satisfies DevSeedKnowledgeGraphRealUnavailable[],
  DevSeedKnowledgeGraphDemoPlanProjectTask: [
    { key: 'text 8', title: 'text 9', description: 'text 0', labels: ['text 1'], displayId: 1.5, done: true, archived: true, lane: 'text 2', branchName: 'text 3', baseBranch: 'text 4', worktreePath: 'text 5' },
    { key: 'text 6', title: 'text 7', description: 'text 8', labels: [], displayId: 0, done: false, archived: false },
    { key: 'text 6', title: 'text 7', description: 'text 8', labels: [], displayId: 0, done: false, archived: false, branchName: null, baseBranch: null, worktreePath: null },
  ] satisfies NonNullable<NonNullable<DevSeedKnowledgeGraphDemoPlan['projects']>[number]['tasks']>[number][],
  DevSeedKnowledgeGraphDemoPlanProjectBacklogItem: [
    { title: 'text 9', description: 'text 0', priority: 1.5, labels: ['text 1'] },
    { title: 'text 2', description: 'text 3', priority: 0, labels: [] },
  ] satisfies NonNullable<NonNullable<DevSeedKnowledgeGraphDemoPlan['projects']>[number]['backlog']>[number][],
  DevSeedKnowledgeGraphDemoPlanProjectSession: [
    { key: 'text 4', taskKey: 'text 5', agent: 'text 6', agentSessionId: 'text 7', cwd: 'text 8' },
    { key: 'text 9', taskKey: 'text 0', agent: 'text 1', agentSessionId: null, cwd: 'text 2' },
  ] satisfies NonNullable<NonNullable<DevSeedKnowledgeGraphDemoPlan['projects']>[number]['sessions']>[number][],
  DevSeedKnowledgeGraphDemoPlanProject: [
    { key: 'text 3', name: 'text 4', path: 'text 5', defaultAgent: 'text 6', columnAgents: { b: 'text 7', a: 'text 8' }, tasks: [{ key: 'text 9', title: 'text 0', description: 'text 1', labels: ['text 2'], displayId: 1.5, done: true, archived: true, lane: 'text 3', branchName: 'text 4', baseBranch: 'text 5', worktreePath: 'text 6' }], backlog: [{ title: 'text 7', description: 'text 8', priority: 1.5, labels: ['text 9'] }], sessions: [{ key: 'text 0', taskKey: 'text 1', agent: 'text 2', agentSessionId: 'text 3', cwd: 'text 4' }] },
    { key: 'text 5', name: 'text 6', path: 'text 7', defaultAgent: 'text 8', tasks: [], backlog: [], sessions: [] },
  ] satisfies NonNullable<DevSeedKnowledgeGraphDemoPlan['projects']>[number][],
  DevSeedKnowledgeGraphDemoPlan: [
    { projects: [{ key: 'text 9', name: 'text 0', path: 'text 1', defaultAgent: 'text 2', columnAgents: { b: 'text 3', a: 'text 4' }, tasks: [{ key: 'text 5', title: 'text 6', description: 'text 7', labels: [], displayId: 1.5, done: true, archived: true, lane: 'text 8', branchName: 'text 9', baseBranch: 'text 0', worktreePath: 'text 1' }], backlog: [{ title: 'text 2', description: 'text 3', priority: 1.5, labels: [] }], sessions: [{ key: 'text 4', taskKey: 'text 5', agent: 'text 6', agentSessionId: 'text 7', cwd: 'text 8' }] }] },
    { projects: [] },
  ] satisfies DevSeedKnowledgeGraphDemoPlan[],
  DevSeedKnowledgeGraphDemoResultProject: [
    { key: 'text 9', projectId: 'text 0', taskKeys: { b: 'text 1', a: 'text 2' }, sessionKeys: { b: 'text 3', a: 'text 4' }, mcpUrl: 'text 5' },
    { key: 'text 6', projectId: 'text 7', taskKeys: {}, sessionKeys: {}, mcpUrl: null },
  ] satisfies NonNullable<DevSeedKnowledgeGraphDemoResult['projects']>[number][],
  DevSeedKnowledgeGraphDemoResult: [
    { projects: [{ key: 'text 8', projectId: 'text 9', taskKeys: { b: 'text 0', a: 'text 1' }, sessionKeys: { b: 'text 2', a: 'text 3' }, mcpUrl: 'text 4' }], mcpToken: 'text 5' },
    { projects: [], mcpToken: null },
  ] satisfies DevSeedKnowledgeGraphDemoResult[],
  DevSeedUsageDataResult: [
    { sessions: 1.5, turns: 1.5, days: 1.5, projects: 1.5 },
    { sessions: 0, turns: 0, days: 0, projects: 0 },
  ] satisfies DevSeedUsageDataResult[],
  DevSeedArtifactsResult: [
    { artifacts: 1.5 },
    { artifacts: 0 },
  ] satisfies DevSeedArtifactsResult[],
  DevSeedLargeConversationResult: [
    { sessionId: 'text 6', taskId: 'text 7', turnsAdded: 1.5, totalTurns: 1.5, filePath: 'text 8' },
    { sessionId: 'text 9', taskId: 'text 0', turnsAdded: 0, totalTurns: 0, filePath: 'text 1' },
  ] satisfies DevSeedLargeConversationResult[],
};

export const values = {

};
