import type { PopOutAdoption, PopOutDescriptor, PopOutKind } from '../../../../../src/shared/pop-out/pop-out';

export const samples = {
  PopOutDescriptor: [
    { kind: 'stats', params: {} },
    { kind: 'changes', params: { taskId: 'text 1', projectId: 'text 2' } },
    { kind: 'browser', params: { taskId: 'text 1', projectId: 'text 2' } },
    { kind: 'monitor', params: {} },
    { kind: 'changes-file', params: { taskId: 'text 1', projectId: 'text 2', filePath: 'src/a.ts', scope: 'branch', commitOid: 'text 3', range: { base: 'text 4', head: 'text 5' }, projectPath: 'text 6', worktreePath: 'text 7', baseBranch: 'main', status: 'R', oldPath: 'src/b.ts', binary: false, taskDisplayId: 1, taskTitle: 'text 8' } },
    { kind: 'changes-file', params: { taskId: 'text 1', projectId: 'text 2', filePath: 'src/a.ts', projectPath: 'text 6', baseBranch: 'main', status: 'M', binary: true, taskDisplayId: 1, taskTitle: 'text 8' } },
    { kind: 'knowledge-graph', params: {} },
    { kind: 'command-terminal', params: { projectId: 'text 1', projectName: 'text 2', focusSessionId: 'text 3' } },
    { kind: 'command-terminal', params: { projectId: 'text 1', projectName: 'text 2' } },
    { kind: 'workflows', params: { homeProjectId: 'text 1', workflowId: 'text 2' } },
    { kind: 'workflows', params: {} },
    { kind: 'shell', params: { taskId: 'text 1', projectId: 'text 2' } },
    { kind: 'task-detail', params: { taskId: 'text 1', projectId: 'text 2', artifactsView: true, artifactId: 'text 3', version: 'original', place: { artifactId: 'text 3', x: 1.5, y: 0, zoom: 1, fit: 'view' }, taskDisplayId: 1, taskTitle: 'text 4' } },
    { kind: 'task-detail', params: { taskId: 'text 1', projectId: 'text 2', version: 2, taskDisplayId: 1, taskTitle: 'text 4' } },
    { kind: 'task-detail', params: { taskId: 'text 1', projectId: 'text 2', taskDisplayId: 1, taskTitle: 'text 4' } },
  ] satisfies PopOutDescriptor[],
  PopOutAdoption: [
    { descriptor: { kind: 'monitor', params: {} }, seed: null },
    { descriptor: { kind: 'monitor', params: {} }, seed: { filePath: 'a' } },
    { descriptor: { kind: 'monitor', params: {} } },
  ] satisfies PopOutAdoption[],
};

export const values = {
  PopOutKind: Object.keys({ stats: true, changes: true, browser: true, monitor: true, 'changes-file': true, 'knowledge-graph': true, 'command-terminal': true, workflows: true, shell: true, 'task-detail': true } satisfies Record<PopOutKind, true>),
};
