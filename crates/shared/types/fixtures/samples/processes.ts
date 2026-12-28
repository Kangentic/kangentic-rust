import type { DevPortLease, LeftoverKeptReason, LeftoverProcess, LeftoverProcessReport, LeftoverStopOutcome, LeftoverStopSettled, StopScriptFailedEvent, StopScriptFailure } from '../../../../../src/shared/types';

export const samples = {
  DevPortLease: [
    { port: 1.5, projectId: 'text 4', taskId: 'text 5', allocatedAt: 'text 6' },
    { port: 0, projectId: 'text 7', taskId: 'text 8', allocatedAt: 'text 9' },
  ] satisfies DevPortLease[],
  LeftoverProcess: [
    { id: 'text 0', taskId: 'text 1', taskTitle: 'text 2', pid: 1.5, label: 'text 3', outcome: 'kept', reason: 'outside', place: 'project' },
    { id: 'text 4', taskId: 'text 5', taskTitle: 'text 6', pid: 0, label: 'text 7', outcome: 'stopped', reason: null, place: 'worktree' },
  ] satisfies LeftoverProcess[],
  LeftoverProcessReport: [
    { id: 'text 8', stoppingEnabled: true, processes: [{ id: 'text 9', taskId: 'text 0', taskTitle: 'text 1', pid: 1.5, label: 'text 2', outcome: 'kept', reason: 'outside', place: 'project' }], reportedAt: 'text 3' },
    { id: 'text 4', stoppingEnabled: false, processes: [], reportedAt: 'text 5' },
  ] satisfies LeftoverProcessReport[],
  LeftoverStopSettled: [
    { processId: 'text 6', outcome: 'failed' },
    { processId: 'text 7', outcome: 'stopped' },
  ] satisfies LeftoverStopSettled[],
  StopScriptFailure: [
    { kind: 'exit-code', exitCode: 1.5, detail: 'text 8' },
    { kind: 'exit-code', exitCode: 0, detail: 'text 9' },
    { kind: 'timeout', timeoutMs: 1.5 },
    { kind: 'timeout', timeoutMs: 0 },
    { kind: 'error', detail: 'text 0' },
    { kind: 'error', detail: 'text 1' },
  ] satisfies StopScriptFailure[],
  StopScriptFailedEvent: [
    { projectId: 'text 2', taskId: 'text 3', taskTitle: 'text 4', failure: { kind: 'error', detail: 'text 5' } },
    { projectId: 'text 6', taskId: 'text 7', taskTitle: 'text 8', failure: { kind: 'exit-code', exitCode: 0, detail: 'text 9' } },
  ] satisfies StopScriptFailedEvent[],
};

export const values = {
  LeftoverKeptReason: Object.keys({ window: true, multiplexer: true, shared: true, outside: true } satisfies Record<LeftoverKeptReason, true>),
  LeftoverProcessOutcome: Object.keys({ stopped: true, failed: true, kept: true } satisfies Record<NonNullable<LeftoverProcess['outcome']>, true>),
  LeftoverProcessPlace: Object.keys({ worktree: true, project: true } satisfies Record<NonNullable<LeftoverProcess['place']>, true>),
  LeftoverStopOutcome: Object.keys({ stopped: true, ended: true, failed: true } satisfies Record<LeftoverStopOutcome, true>),
};
