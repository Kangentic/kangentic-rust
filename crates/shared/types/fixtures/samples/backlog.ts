import type { BacklogAttachment, BacklogDemoteInput, BacklogPromoteInput, BacklogTask, BacklogTaskCreateInput, BacklogTaskUpdateInput } from '../../../../../src/shared/types';

export const samples = {
  BacklogTask: [
    { id: 'text 6', title: 'text 7', description: 'text 8', priority: 1.5, labels: ['text 9'], position: 1.5, assignee: 'text 0', due_date: 'text 1', item_type: 'text 2', external_id: 'text 3', external_source: 'text 4', external_url: 'text 5', external_repository: 'text 6', sync_status: 'text 7', external_metadata: { b: { any: [1, null] }, a: { any: [1, null] } }, attachment_count: 1.5, created_at: 'text 8', updated_at: 'text 9' },
    { id: 'text 0', title: 'text 1', description: 'text 2', priority: 0, labels: [], position: 0, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null, external_url: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: 'text 3', updated_at: 'text 4' },
    { id: 'text 0', title: 'text 1', description: 'text 2', priority: 0, labels: [], position: 0, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null, external_url: null, external_repository: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: 'text 3', updated_at: 'text 4' },
  ] satisfies BacklogTask[],
  BacklogAttachment: [
    { id: 'text 4', backlog_task_id: 'text 5', filename: 'text 6', file_path: 'text 7', media_type: 'text 8', size_bytes: 1.5, created_at: 'text 9' },
    { id: 'text 0', backlog_task_id: 'text 1', filename: 'text 2', file_path: 'text 3', media_type: 'text 4', size_bytes: 0, created_at: 'text 5' },
  ] satisfies BacklogAttachment[],
  BacklogTaskCreateInputPendingAttachment: [
    { filename: 'text 5', data: 'text 6', media_type: 'text 7' },
    { filename: 'text 8', data: 'text 9', media_type: 'text 0' },
  ] satisfies NonNullable<BacklogTaskCreateInput['pendingAttachments']>[number][],
  BacklogTaskCreateInput: [
    { title: 'text 1', description: 'text 2', priority: 1.5, labels: ['text 3'], assignee: 'text 4', itemType: 'text 5', dueDate: 'text 6', externalId: 'text 7', externalSource: 'text 8', externalUrl: 'text 9', externalRepository: 'text 0', syncStatus: 'text 1', externalMetadata: { b: { any: [1, null] }, a: { any: [1, null] } }, pendingAttachments: [{ filename: 'text 2', data: 'text 3', media_type: 'text 4' }], issueLinks: [{ url: 'text 5', tracker: 'bitbucket', issue_id: 'text 6', display_id: 'text 7', repository: 'text 8', title: 'text 9' }] },
    { title: 'text 0' },
  ] satisfies BacklogTaskCreateInput[],
  BacklogTaskUpdateInputPendingAttachment: [
    { filename: 'text 1', data: 'text 2', media_type: 'text 3' },
    { filename: 'text 4', data: 'text 5', media_type: 'text 6' },
  ] satisfies NonNullable<BacklogTaskUpdateInput['pendingAttachments']>[number][],
  BacklogTaskUpdateInput: [
    { id: 'text 7', title: 'text 8', description: 'text 9', priority: 1.5, labels: ['text 0'], pendingAttachments: [{ filename: 'text 1', data: 'text 2', media_type: 'text 3' }] },
    { id: 'text 4' },
  ] satisfies BacklogTaskUpdateInput[],
  BacklogPromoteInput: [
    { backlogTaskIds: ['text 5'], targetSwimlaneId: 'text 6' },
    { backlogTaskIds: [], targetSwimlaneId: 'text 7' },
  ] satisfies BacklogPromoteInput[],
  BacklogDemoteInput: [
    { taskId: 'text 8', priority: 1.5, labels: ['text 9'] },
    { taskId: 'text 0' },
  ] satisfies BacklogDemoteInput[],
};

export const values = {

};
