import type { ExternalIssue, ExternalSource, FileAttachmentRef, ImportCacheQuery, ImportCachedResult, ImportCheckCliResult, ImportExecuteInput, ImportExecuteResult, ImportFetchInput, ImportFetchResult, ImportReconcileInput, ImportReconcileResult, ImportSource } from '../../../../../src/shared/types';

export const samples = {
  ImportSource: [
    { id: 'text 1', source: 'script', label: 'text 2', repository: 'text 3', url: 'text 4', createdAt: 'text 5', scopeKind: 'group', host: 'text 7', taskLabel: 'text 6' },
    { id: 'text 8', source: 'github_issues', label: 'text 9', repository: 'text 0', url: 'text 1', createdAt: 'text 2' },
  ] satisfies ImportSource[],
  ExternalIssue: [
    { externalId: 'text 3', externalSource: 'script', externalUrl: 'text 4', title: 'text 5', body: 'text 6', labels: ['text 7'], assignee: 'text 8', state: 'text 9', stateCategory: 'closed', workItemType: 'text 0', displayId: 'text 1', priority: 'text 2', dueDate: 'text 3', stateOrder: 1.5, createdAt: 'text 4', updatedAt: 'text 5', alreadyImported: true, attachmentCount: 1.5, fileAttachments: [{ url: 'text 6', filename: 'text 7', sizeBytes: 1.5, externalRef: 'text 8' }] },
    { externalId: 'text 9', externalSource: 'github_issues', externalUrl: 'text 0', title: 'text 1', body: 'text 2', labels: [], assignee: null, state: 'text 3', stateCategory: 'open', createdAt: 'text 4', updatedAt: 'text 5', alreadyImported: false, attachmentCount: 0 },
  ] satisfies ExternalIssue[],
  FileAttachmentRef: [
    { url: 'text 6', filename: 'text 7', sizeBytes: 1.5, externalRef: 'text 8' },
    { url: 'text 9', filename: 'text 0', sizeBytes: 0 },
  ] satisfies FileAttachmentRef[],
  ImportFetchInput: [
    { source: 'script', repository: 'text 1', page: 1.5, perPage: 1.5, state: 'all', since: 'text 2', searchQuery: 'text 3' },
    { source: 'github_issues', repository: 'text 4', page: 0, perPage: 0 },
  ] satisfies ImportFetchInput[],
  ImportFetchResult: [
    { issues: [{ externalId: 'text 5', externalSource: 'script', externalUrl: 'text 6', title: 'text 7', body: 'text 8', labels: ['text 9'], assignee: 'text 0', state: 'text 1', stateCategory: 'closed', workItemType: 'text 2', displayId: 'text 3', priority: 'text 4', dueDate: 'text 5', stateOrder: 1.5, createdAt: 'text 6', updatedAt: 'text 7', alreadyImported: true, attachmentCount: 1.5, fileAttachments: [{ url: 'text 8', filename: 'text 9', sizeBytes: 1.5, externalRef: 'text 0' }] }], totalCount: 1.5, hasNextPage: true },
    { issues: [], totalCount: 0, hasNextPage: false },
  ] satisfies ImportFetchResult[],
  ImportExecuteInputIssue: [
    { externalId: 'text 1', externalUrl: 'text 2', title: 'text 3', body: 'text 4', labels: ['text 5'], assignee: 'text 6', fileAttachments: [{ url: 'text 7', filename: 'text 8', sizeBytes: 1.5, externalRef: 'text 9' }], priority: 'text 0', itemType: 'text 1', dueDate: 'text 2' },
    { externalId: 'text 3', externalUrl: 'text 4', title: 'text 5', body: 'text 6', labels: [], assignee: null },
  ] satisfies NonNullable<ImportExecuteInput['issues']>[number][],
  ImportExecuteInput: [
    { source: 'script', repository: 'text 7', sourceId: 'text 8', taskLabel: 'text 9', issues: [{ externalId: 'text 0', externalUrl: 'text 1', title: 'text 2', body: 'text 3', labels: ['text 4'], assignee: 'text 5', fileAttachments: [{ url: 'text 6', filename: 'text 7', sizeBytes: 1.5, externalRef: 'text 8' }], priority: 'text 9', itemType: 'text 0', dueDate: 'text 1' }] },
    { source: 'github_issues', repository: 'text 2', issues: [] },
  ] satisfies ImportExecuteInput[],
  ImportExecuteResult: [
    { imported: 1.5, skippedDuplicates: 1.5, skippedAttachments: 1.5, detailUnavailable: 1.5, items: [{ id: 'text 3', title: 'text 4', description: 'text 5', priority: 1.5, labels: ['text 6'], position: 1.5, assignee: 'text 7', due_date: 'text 8', item_type: 'text 9', external_id: 'text 0', external_source: 'text 1', external_url: 'text 2', external_repository: 'text 3', sync_status: 'text 4', external_metadata: { b: { any: [1, null] }, a: { any: [1, null] } }, attachment_count: 1.5, created_at: 'text 5', updated_at: 'text 6' }] },
    { imported: 0, skippedDuplicates: 0, skippedAttachments: 0, items: [] },
  ] satisfies ImportExecuteResult[],
  ImportCacheQuery: [
    { source: 'script', repository: 'text 7', projectId: 'text 8' },
    { source: 'github_issues', repository: 'text 9' },
  ] satisfies ImportCacheQuery[],
  ImportReconcileInput: [
    { source: 'script', repository: 'text 0', projectId: 'text 1', mode: 'full' },
    { source: 'github_issues', repository: 'text 2' },
  ] satisfies ImportReconcileInput[],
  ImportCachedResult: [
    { issues: [{ externalId: 'text 3', externalSource: 'script', externalUrl: 'text 4', title: 'text 5', body: 'text 6', labels: ['text 7'], assignee: 'text 8', state: 'text 9', stateCategory: 'closed', workItemType: 'text 0', displayId: 'text 1', priority: 'text 2', dueDate: 'text 3', stateOrder: 1.5, createdAt: 'text 4', updatedAt: 'text 5', alreadyImported: true, attachmentCount: 1.5, fileAttachments: [{ url: 'text 6', filename: 'text 7', sizeBytes: 1.5, externalRef: 'text 8' }] }] },
    { issues: [] },
  ] satisfies ImportCachedResult[],
  ImportReconcileResult: [
    { issues: [{ externalId: 'text 9', externalSource: 'script', externalUrl: 'text 0', title: 'text 1', body: 'text 2', labels: ['text 3'], assignee: 'text 4', state: 'text 5', stateCategory: 'closed', workItemType: 'text 6', displayId: 'text 7', priority: 'text 8', dueDate: 'text 9', stateOrder: 1.5, createdAt: 'text 0', updatedAt: 'text 1', alreadyImported: true, attachmentCount: 1.5, fileAttachments: [{ url: 'text 2', filename: 'text 3', sizeBytes: 1.5, externalRef: 'text 4' }] }], added: 1.5, updated: 1.5, removed: 1.5 },
    { issues: [], added: 0, updated: 0, removed: 0 },
  ] satisfies ImportReconcileResult[],
  ImportCheckCliResult: [
    { available: true, authenticated: true, error: 'text 5' },
    { available: false, authenticated: false },
  ] satisfies ImportCheckCliResult[],
};

export const values = {
  ExternalSource: Object.keys({ github_issues: true, github_projects: true, azure_devops: true, asana: true, jira: true, linear: true, trello: true, obsidian_notes: true, obsidian_checklist: true, gitlab: true, bitbucket: true, script: true } satisfies Record<ExternalSource, true>),
  ImportSourceScopeKind: Object.keys({ project: true, group: true } satisfies Record<NonNullable<ImportSource['scopeKind']>, true>),
  ExternalIssueStateCategory: Object.keys({ open: true, closed: true } satisfies Record<NonNullable<ExternalIssue['stateCategory']>, true>),
  ImportFetchInputState: Object.keys({ open: true, closed: true, all: true } satisfies Record<NonNullable<ImportFetchInput['state']>, true>),
  ImportReconcileInputMode: Object.keys({ incremental: true, full: true } satisfies Record<NonNullable<ImportReconcileInput['mode']>, true>),
};
