import type { Project, ProjectCreateInput, ProjectDeleteResult, ProjectEnsureGitResult, ProjectFolderLeft, ProjectGroup, ProjectGroupCreateInput, ProjectMoveProgress, ProjectOpenByPathOverrides, ProjectPathProbe, ProjectRelocateMode, ProjectRelocateOptions, ProjectRelocateResult, ProjectRelocateWarning, ProjectSearchEntriesInput, ProjectSearchEntriesResult, ProjectSearchEntry, ProjectSearchEntryKind } from '../../../../../src/shared/types';

export const samples = {
  ProjectGroup: [
    { id: 'text 1', name: 'text 2', position: 1.5, is_collapsed: true },
    { id: 'text 3', name: 'text 4', position: 0, is_collapsed: false },
  ] satisfies ProjectGroup[],
  ProjectGroupCreateInput: [
    { name: 'text 5' },
    { name: 'text 6' },
  ] satisfies ProjectGroupCreateInput[],
  Project: [
    { id: 'text 7', name: 'text 8', path: 'text 9', github_url: 'text 0', default_agent: 'text 1', default_model: 'text 2', default_effort: 'text 3', group_id: 'text 4', position: 1.5, remote: { hostId: 'text 5', path: 'text 6' }, last_opened: 'text 7', created_at: 'text 8' },
    { id: 'text 9', name: 'text 0', path: 'text 1', github_url: null, default_agent: 'text 2', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 'text 3', created_at: 'text 4' },
    { id: 'text 9', name: 'text 0', path: 'text 1', github_url: null, default_agent: 'text 2', default_model: null, default_effort: null, group_id: null, position: 0, remote: null, last_opened: 'text 3', created_at: 'text 4' },
  ] satisfies Project[],
  ProjectSearchEntry: [
    { path: 'text 5', kind: 'directory', parentPath: 'text 6' },
    { path: 'text 7', kind: 'file' },
  ] satisfies ProjectSearchEntry[],
  ProjectSearchEntriesInput: [
    { cwd: 'text 8', query: 'text 9', limit: 1.5 },
    { cwd: 'text 0', query: 'text 1', limit: 0 },
  ] satisfies ProjectSearchEntriesInput[],
  ProjectSearchEntriesResult: [
    { entries: [{ path: 'text 2', kind: 'directory', parentPath: 'text 3' }], truncated: true },
    { entries: [], truncated: false },
  ] satisfies ProjectSearchEntriesResult[],
  ProjectRelocateOptions: [
    { mode: 'move' },
    {  },
  ] satisfies ProjectRelocateOptions[],
  ProjectFolderLeft: [
    { path: 'text 4', reported: true },
    { path: 'text 5', reported: false },
  ] satisfies ProjectFolderLeft[],
  ProjectDeleteResult: [
    { folderLeft: { path: 'text 6', reported: true } },
    { folderLeft: null },
  ] satisfies ProjectDeleteResult[],
  ProjectRelocateResult: [
    { project: { id: 'text 7', name: 'text 8', path: 'text 9', github_url: 'text 0', default_agent: 'text 1', default_model: 'text 2', default_effort: 'text 3', group_id: 'text 4', position: 1.5, remote: { hostId: 'text 5', path: 'text 6' }, last_opened: 'text 7', created_at: 'text 8' }, warnings: ['source-delete-failed'] },
    { project: { id: 'text 9', name: 'text 0', path: 'text 1', github_url: null, default_agent: 'text 2', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 'text 3', created_at: 'text 4' }, warnings: [] },
  ] satisfies ProjectRelocateResult[],
  ProjectMoveProgress: [
    { projectId: 'text 5', phase: 'copying', copiedEntries: 1.5, totalEntries: 1.5 },
    { projectId: 'text 6', phase: 'moving', copiedEntries: 0, totalEntries: 0 },
  ] satisfies ProjectMoveProgress[],
  ProjectCreateInput: [
    { name: 'text 7', path: 'text 8', remote: { hostId: 'text 9', path: 'text 0' }, github_url: 'text 1', default_agent: 'text 2', default_model: 'text 3', default_effort: 'text 4' },
    { name: 'text 5', path: 'text 6' },
    { name: 'text 5', path: 'text 6', remote: null, default_model: null, default_effort: null },
  ] satisfies ProjectCreateInput[],
  ProjectOpenByPathOverrides: [
    { name: 'text 7', defaultAgent: 'text 8' },
    {  },
  ] satisfies ProjectOpenByPathOverrides[],
  ProjectPathProbe: [
    { exists: true, isDirectory: true, isGitRepo: true, isInsideWorktree: true, hasCommits: true, currentBranch: 'text 9', suggestedName: 'text 0', alreadyRegisteredProjectId: 'text 1' },
    { exists: false, isDirectory: false, isGitRepo: false, isInsideWorktree: false, hasCommits: false, currentBranch: null, suggestedName: 'text 2', alreadyRegisteredProjectId: null },
  ] satisfies ProjectPathProbe[],
  ProjectEnsureGitResult: [
    { ok: true, created: true, error: 'text 3' },
    { ok: false, created: false, error: null },
  ] satisfies ProjectEnsureGitResult[],
};

export const values = {
  ProjectSearchEntryKind: Object.keys({ file: true, directory: true } satisfies Record<ProjectSearchEntryKind, true>),
  ProjectRelocateMode: Object.keys({ repoint: true, move: true } satisfies Record<ProjectRelocateMode, true>),
  ProjectRelocateWarning: Object.keys({ 'source-delete-failed': true } satisfies Record<ProjectRelocateWarning, true>),
  ProjectMoveProgressPhase: Object.keys({ moving: true, copying: true } satisfies Record<NonNullable<ProjectMoveProgress['phase']>, true>),
};
