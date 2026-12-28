import type { AutomationConfig, AutomationInterruptedSummary, AutomationRun, AutomationRunAgainResult, AutomationRunCheck, AutomationRunFailure, AutomationRunStatus, AutomationTaskFilter, AutomationTrigger, AutomationType, AutomationWriteInput, BackgroundCallJob, BackgroundCallOutcome, ColumnAutomation, TextMatchSource } from '../../../../../src/shared/types';

export const samples = {
  AutomationConfig: [
    { url: 'text 2', method: 'PUT', body: 'text 3', headers: { b: 'text 4', a: 'text 5' }, message: 'text 6', mode: 'deferred', command: 'text 7', script: 'text 8', timeoutMinutes: 1.5, workingDir: 'project', title: 'text 9', targetColumn: 'text 0', agent: 'text 1', promptTemplate: 'text 2', nonInteractive: true },
    {  },
  ] satisfies AutomationConfig[],
  ColumnAutomation: [
    { id: 'text 3', swimlane_id: 'text 4', name: 'text 5', type: 'spawn_agent', trigger: 'exit', position: 1.5, enabled: true, config: { url: 'text 6', method: 'PUT', body: 'text 7', headers: { b: 'text 8', a: 'text 9' }, message: 'text 0', mode: 'deferred', command: 'text 1', script: 'text 2', timeoutMinutes: 1.5, workingDir: 'project', title: 'text 3', targetColumn: 'text 4', agent: 'text 5', promptTemplate: 'text 6', nonInteractive: true }, condition: 'text 7', final_line: 'text 8', text_match_source: 'user', filter: { priorities: { with: [1.5], without: [] }, labels: { with: ['text 9'], without: [] } }, max_runs: 1.5, created_at: 'text 0', updated_at: 'text 1' },
    { id: 'text 2', swimlane_id: 'text 3', name: 'text 4', type: 'send_message', trigger: 'enter', position: 0, enabled: false, config: {  }, condition: null, final_line: null, text_match_source: 'agent', filter: null, max_runs: null, created_at: 'text 5', updated_at: 'text 6' },
  ] satisfies ColumnAutomation[],
  AutomationTaskFilter: [
    { priorities: { with: [1.5], without: [] }, labels: { with: ['text 7'], without: [] } },
    { priorities: { with: [0], without: [] }, labels: { with: ['text 8'], without: [] } },
  ] satisfies AutomationTaskFilter[],
  AutomationWriteInput: [
    { id: 'text 9', name: 'text 0', type: 'spawn_agent', trigger: 'exit', enabled: true, config: { url: 'text 1', method: 'PUT', body: 'text 2', headers: { b: 'text 3', a: 'text 4' }, message: 'text 5', mode: 'deferred', command: 'text 6', script: 'text 7', timeoutMinutes: 1.5, workingDir: 'project', title: 'text 8', targetColumn: 'text 9', agent: 'text 0', promptTemplate: 'text 1', nonInteractive: true }, condition: 'text 2', final_line: 'text 3', text_match_source: 'user', filter: { priorities: { with: [1.5], without: [] }, labels: { with: ['text 4'], without: [] } }, max_runs: 1.5 },
    { name: 'text 5', type: 'send_message', trigger: 'enter', enabled: false, config: {  }, final_line: null, text_match_source: 'agent', filter: null },
    { name: 'text 5', type: 'send_message', trigger: 'enter', enabled: false, config: {  }, condition: null, final_line: null, text_match_source: 'agent', filter: null, max_runs: null },
  ] satisfies AutomationWriteInput[],
  AutomationRunFailure: [
    { runId: 'text 6', automationId: 'text 7', automationName: 'text 8', columnName: 'text 9', taskId: 'text 0', taskTitle: 'text 1', projectId: 'text 2', status: 'interrupted', detail: 'text 3', runAgainOffered: false },
    { runId: 'text 4', automationId: 'text 5', automationName: 'text 6', columnName: 'text 7', taskId: 'text 8', taskTitle: 'text 9', projectId: 'text 0', status: 'failed', detail: null },
  ] satisfies AutomationRunFailure[],
  AutomationRun: [
    { id: 'text 1', automation_id: 'text 2', automation_name: 'text 3', type: 'spawn_agent', task_id: 'text 4', swimlane_id: 'text 5', trigger: 'exit', status: 'interrupted', detail: 'text 6', attempts: 1.5, started_at: 'text 7', finished_at: 'text 8', condition_met: true, condition_reason: 'text 9', final_line_met: true, final_line_reason: 'text 0', check: { callId: 'text 1', agent: 'text 2', model: 'text 3', modelReported: true, effort: 'text 4', inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5, outcome: 'timed_out', rowsAnswered: 1.5 } },
    { id: 'text 5', automation_id: 'text 6', automation_name: 'text 7', type: 'send_message', task_id: 'text 8', swimlane_id: 'text 9', trigger: 'enter', status: 'running', detail: null, attempts: 0, started_at: 'text 0', finished_at: null, condition_met: null, condition_reason: null, final_line_met: null, final_line_reason: null },
    { id: 'text 5', automation_id: 'text 6', automation_name: 'text 7', type: 'send_message', task_id: 'text 8', swimlane_id: 'text 9', trigger: 'enter', status: 'running', detail: null, attempts: 0, started_at: 'text 0', finished_at: null, condition_met: null, condition_reason: null, final_line_met: null, final_line_reason: null, check: null },
  ] satisfies AutomationRun[],
  AutomationRunCheck: [
    { callId: 'text 1', agent: 'text 2', model: 'text 3', modelReported: true, effort: 'text 4', inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5, outcome: 'timed_out', rowsAnswered: 1.5 },
    { callId: 'text 5', agent: 'text 6', model: null, modelReported: false, effort: null, inputTokens: null, cacheCreationInputTokens: null, cacheReadInputTokens: null, outputTokens: null, costUsd: null, durationMs: 0, outcome: 'succeeded', rowsAnswered: 0 },
  ] satisfies AutomationRunCheck[],
  AutomationRunAgainResult: [
    { ok: true, runId: 'text 7', automationName: 'text 8', columnName: 'text 9', status: 'interrupted', detail: 'text 0' },
    { ok: true, runId: 'text 1', automationName: 'text 2', columnName: 'text 3', status: 'running', detail: null },
    { ok: false, error: 'text 4' },
    { ok: false, error: 'text 5' },
  ] satisfies AutomationRunAgainResult[],
  AutomationInterruptedSummary: [
    { projectId: 'text 6', count: 1.5 },
    { projectId: 'text 7', count: 0 },
  ] satisfies AutomationInterruptedSummary[],
};

export const values = {
  AutomationType: Object.keys({ send_message: true, run_script: true, webhook: true, notify: true, move_to_column: true, spawn_agent: true } satisfies Record<AutomationType, true>),
  AutomationTrigger: Object.keys({ enter: true, turn_end: true, exit: true } satisfies Record<AutomationTrigger, true>),
  AutomationConfigWorkingDir: Object.keys({ worktree: true, project: true } satisfies Record<NonNullable<AutomationConfig['workingDir']>, true>),
  AutomationConfigMethod: Object.keys({ GET: true, POST: true, PUT: true } satisfies Record<NonNullable<AutomationConfig['method']>, true>),
  TextMatchSource: Object.keys({ agent: true, user: true } satisfies Record<TextMatchSource, true>),
  AutomationRunFailureStatus: Object.keys({ failed: true, interrupted: true } satisfies Record<NonNullable<AutomationRunFailure['status']>, true>),
  AutomationRunStatus: Object.keys({ running: true, succeeded: true, failed: true, skipped: true, interrupted: true } satisfies Record<AutomationRunStatus, true>),
  BackgroundCallJob: Object.keys({ condition_check: true, workflow_step: true, task_summary: true, task_title: true, terminal_name: true, git_draft: true } satisfies Record<BackgroundCallJob, true>),
  BackgroundCallOutcome: Object.keys({ succeeded: true, failed: true, timed_out: true } satisfies Record<BackgroundCallOutcome, true>),
};
