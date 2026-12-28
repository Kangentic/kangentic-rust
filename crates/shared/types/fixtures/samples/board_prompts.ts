import type { BoardPromptChange, BoardPromptChangeResult, BoardPromptEntry, BoardPromptFiles, BoardPromptInput, BoardPromptScope, OwnPromptEntry, PromptStarterId, StarterPromptEntry } from '../../../../../src/shared/board/board-prompts';
import type { LegacyBoardPrompt, LegacyBoardPromptLibrary } from '../../../../../src/shared/board/board-prompts-legacy';
import type { BoardPromptSendResult } from '../../../../../src/shared/types';

export const samples = {
  BoardPromptSendResult: [
    { outcome: 'held' },
    { outcome: 'sent' },
  ] satisfies BoardPromptSendResult[],
  LegacyBoardPrompt: [
    { id: 'text 0', name: 'text 1', body: 'text 2', icon: 'text 3' },
    { id: 'text 4', name: 'text 5', body: 'text 6', icon: 'text 7' },
  ] satisfies LegacyBoardPrompt[],
  LegacyBoardPromptLibraryBuiltIn: [
    { icon: 'text 8', name: 'text 9', body: 'text 0' },
    {  },
  ] satisfies NonNullable<LegacyBoardPromptLibrary['builtIn']>[],
  LegacyBoardPromptLibrary: [
    { custom: [{ id: 'text 1', name: 'text 2', body: 'text 3', icon: 'text 4' }], builtIn: { icon: 'text 5', name: 'text 6', body: 'text 7' }, order: ['text 8'] },
    { custom: [] },
  ] satisfies LegacyBoardPromptLibrary[],
  OwnPromptEntry: [
    { id: 'text 9', name: 'text 0', message: 'text 2', icon: 'text 1' },
    { id: 'text 3', name: 'text 4', message: 'text 5' },
  ] satisfies OwnPromptEntry[],
  StarterPromptEntry: [
    { starter: 'suggest-prompts', name: 'text 6', icon: 'text 7', message: 'text 8', removed: true },
    { starter: 'review-board' },
  ] satisfies StarterPromptEntry[],
  BoardPromptEntry: [
    { id: 'text 9', name: 'text 0', message: 'text 2', icon: 'text 1' },
    { id: 'text 3', name: 'text 4', message: 'text 5' },
    { starter: 'suggest-prompts', name: 'text 6', icon: 'text 7', message: 'text 8', removed: true },
    { starter: 'review-board' },
  ] satisfies BoardPromptEntry[],
  BoardPromptFiles: [
    { team: [{ starter: 'suggest-prompts', name: 'text 9', icon: 'text 0', message: 'text 1', removed: true }], local: [{ starter: 'suggest-prompts', name: 'text 2', icon: 'text 3', message: 'text 4', removed: true }] },
    { team: [], local: [] },
  ] satisfies BoardPromptFiles[],
  BoardPromptInput: [
    { id: 'text 5', name: 'text 6', body: 'text 7', icon: 'text 8' },
    { id: 'text 9', name: 'text 0', body: 'text 1', icon: 'text 2' },
  ] satisfies BoardPromptInput[],
  BoardPromptChange: [
    { kind: 'create', prompt: { id: 'text 3', name: 'text 4', body: 'text 5', icon: 'text 6' }, scope: 'personal', position: 1.5 },
    { kind: 'create', prompt: { id: 'text 7', name: 'text 8', body: 'text 9', icon: 'text 0' }, scope: 'team' },
    { kind: 'update', prompt: { id: 'text 1', name: 'text 2', body: 'text 3', icon: 'text 4' }, scope: 'personal', position: 1.5 },
    { kind: 'update', prompt: { id: 'text 5', name: 'text 6', body: 'text 7', icon: 'text 8' } },
    { kind: 'delete', id: 'text 9' },
    { kind: 'delete', id: 'text 0' },
    { kind: 'reorder', ids: ['text 1'] },
    { kind: 'reorder', ids: [] },
    { kind: 'add-starter', starterId: 'suggest-prompts' },
    { kind: 'add-starter', starterId: 'review-board' },
  ] satisfies BoardPromptChange[],
  BoardPromptChangeResult: [
    { ok: true, files: { team: [{ starter: 'suggest-prompts', name: 'text 2', icon: 'text 3', message: 'text 4', removed: true }], local: [{ starter: 'suggest-prompts', name: 'text 5', icon: 'text 6', message: 'text 7', removed: true }] } },
    { ok: true, files: { team: [], local: [] } },
    { ok: false, reason: 'invalid' },
    { ok: false, reason: 'duplicate-name', existingId: 'text 8' },
    { ok: false, reason: 'duplicate-name', existingId: 'text 9' },
    { ok: false, reason: 'stale' },
  ] satisfies BoardPromptChangeResult[],
};

export const values = {
  BoardPromptSendResultOutcome: Object.keys({ sent: true, held: true } satisfies Record<NonNullable<BoardPromptSendResult['outcome']>, true>),
  PromptStarterId: Object.keys({ 'review-board': true, 'right-size-models': true, 'review-backlog': true, 'suggest-prompts': true } satisfies Record<PromptStarterId, true>),
  BoardPromptScope: Object.keys({ team: true, personal: true } satisfies Record<BoardPromptScope, true>),
  BoardPromptChangeResultInvalidReason: Object.keys({ invalid: true } satisfies Record<NonNullable<Extract<BoardPromptChangeResult, { "ok": false; "reason": "invalid" }>['reason']>, true>),
  BoardPromptChangeResultDuplicateNameReason: Object.keys({ 'duplicate-name': true } satisfies Record<NonNullable<Extract<BoardPromptChangeResult, { "ok": false; "reason": "duplicate-name" }>['reason']>, true>),
  BoardPromptChangeResultStaleReason: Object.keys({ stale: true } satisfies Record<NonNullable<Extract<BoardPromptChangeResult, { "ok": false; "reason": "stale" }>['reason']>, true>),
};
