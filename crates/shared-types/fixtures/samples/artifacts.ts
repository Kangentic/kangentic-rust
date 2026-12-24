import type { ArtifactPickedElement, ViewerFit, ViewerRect, ViewerVersionRef } from '../../../../src/shared/artifacts/artifact-viewer-protocol';
import type { ArtifactBoardSize, ArtifactBuildEndedEvent, ArtifactImageInput, ArtifactImportFileInput, ArtifactImportProgress, ArtifactLinkCopy, ArtifactNoteInput, ArtifactNoteRect, ArtifactNoteSender, ArtifactPublishEndedEvent, ArtifactPublishFailure, ArtifactPublishing, ArtifactSendInput, ArtifactSendResult, ArtifactsPlace, HostFile, LocalArtifact, LocalArtifactKind, LocalArtifactOriginal, LocalArtifactOriginalKind, LocalArtifactPublished, LocalArtifactPublishedForm, LocalArtifactSummary, LocalArtifactUrls, LocalArtifactVersion, LocalArtifactsChangedEvent, TaskArtifact, TaskArtifactChanges, TaskArtifactInput, TaskArtifactNameFrom, TaskArtifactSource } from '../../../../src/shared/types';

export const samples = {
  TaskArtifact: [
    { url: 'text 7', name: 'text 8', name_from: 'link', source: 'detected', added_at: 'text 9', account_id: 'text 0' },
    { url: 'text 1', name: null, source: 'user', added_at: 'text 2' },
  ] satisfies TaskArtifact[],
  LocalArtifactOriginal: [
    { kind: 'file', url: 'text 3', file: 'text 4', readable: 'text 5', captured: true, provisional: true, standIn: true, bytes: 1.5, savedAt: 'text 6' },
    { kind: 'web', bytes: 0, savedAt: 'text 7' },
  ] satisfies LocalArtifactOriginal[],
  ArtifactLinkCopy: [
    { outcome: 'saved', artifact: { id: 'text 8', taskId: 'text 9', name: 'text 0', kind: 'canvas', original: { kind: 'file', url: 'text 1', file: 'text 2', readable: 'text 3', captured: true, provisional: true, standIn: true, bytes: 1.5, savedAt: 'text 4' }, versions: [{ number: 1.5, savedAt: 'text 5', bytes: 1.5, pdf: 'text 6', prompt: [], promptFrom: [], promptFromUnknown: true, savedInLane: 'text 7' }], nextVersion: 1.5, createdAt: 'text 8', updatedAt: 'text 9', nameChosen: true, pendingPrompt: ['text 0'], pendingPromptFrom: ['task_agent'], pendingPromptFromUnknown: true, published: { url: 'text 1', version: 1.5, form: 'canvas', files: ['text 2'], accountId: 'text 3', publishedAt: 'text 4' } } },
    { outcome: 'saved', artifact: { id: 'text 5', taskId: 'text 6', name: 'text 7', kind: 'page', original: null, versions: [], nextVersion: 0, createdAt: 'text 8', updatedAt: 'text 9' } },
    { outcome: 'unopened' },
  ] satisfies ArtifactLinkCopy[],
  LocalArtifactVersion: [
    { number: 1.5, savedAt: 'text 0', bytes: 1.5, pdf: 'text 1', prompt: ['text 2'], promptFrom: ['task_agent'], promptFromUnknown: true, savedInLane: 'text 3' },
    { number: 0, savedAt: 'text 4', bytes: 0 },
  ] satisfies LocalArtifactVersion[],
  LocalArtifact: [
    { id: 'text 5', taskId: 'text 6', name: 'text 7', kind: 'canvas', original: { kind: 'file', url: 'text 8', file: 'text 9', readable: 'text 0', captured: true, provisional: true, standIn: true, bytes: 1.5, savedAt: 'text 1' }, versions: [{ number: 1.5, savedAt: 'text 2', bytes: 1.5, pdf: 'text 3', prompt: ['text 4'], promptFrom: ['task_agent'], promptFromUnknown: true, savedInLane: 'text 5' }], nextVersion: 1.5, createdAt: 'text 6', updatedAt: 'text 7', nameChosen: true, pendingPrompt: ['text 8'], pendingPromptFrom: ['task_agent'], pendingPromptFromUnknown: true, published: { url: 'text 9', version: 1.5, form: 'canvas', files: ['text 0'], accountId: 'text 1', publishedAt: 'text 2' } },
    { id: 'text 3', taskId: 'text 4', name: 'text 5', kind: 'page', original: null, versions: [], nextVersion: 0, createdAt: 'text 6', updatedAt: 'text 7' },
  ] satisfies LocalArtifact[],
  LocalArtifactPublished: [
    { url: 'text 8', version: 1.5, form: 'canvas', files: ['text 9'], accountId: 'text 0', publishedAt: 'text 1' },
    { url: 'text 2', version: 0, publishedAt: 'text 3' },
  ] satisfies LocalArtifactPublished[],
  LocalArtifactSummary: [
    { id: 'text 4', name: 'text 5', kind: 'canvas', latestVersion: 1.5, originalKind: 'file', originalUrl: 'text 6', published: { url: 'text 7', version: 1.5, form: 'canvas', files: ['text 8'], accountId: 'text 9', publishedAt: 'text 0' }, createdAt: 'text 1', updatedAt: 'text 2' },
    { id: 'text 3', name: 'text 4', kind: 'page', latestVersion: null, originalKind: null, originalUrl: null, published: null, createdAt: 'text 5', updatedAt: 'text 6' },
  ] satisfies LocalArtifactSummary[],
  LocalArtifactUrls: [
    { viewerUrl: 'text 7' },
    { viewerUrl: 'text 8' },
  ] satisfies LocalArtifactUrls[],
  ArtifactNoteRect: [
    { x: 1.5, y: 1.5, width: 1.5, height: 1.5 },
    { x: 0, y: 0, width: 0, height: 0 },
  ] satisfies ArtifactNoteRect[],
  ArtifactBoardSize: [
    { width: 1.5, height: 1.5 },
    { width: 0, height: 0 },
  ] satisfies ArtifactBoardSize[],
  ArtifactNoteInput: [
    { number: 1.5, text: 'text 9', board: 1.5, boardTitle: 'text 0', selector: 'text 1', elementText: 'text 2', rect: { x: 1.5, y: 1.5, width: 1.5, height: 1.5 }, drawn: [{ x: 1.5, y: 1.5, width: 1.5, height: 1.5 }], boardSize: { width: 1.5, height: 1.5 }, version: 'original' },
    { number: 0, text: 'text 3', board: null },
  ] satisfies ArtifactNoteInput[],
  ArtifactImageInput: [
    { number: 1.5, path: 'text 4' },
    { number: 0, path: 'text 5' },
  ] satisfies ArtifactImageInput[],
  HostFile: [
    { path: 'text 6', shellName: 'text 7' },
    { path: 'text 8', shellName: 'text 9' },
  ] satisfies HostFile[],
  ArtifactSendInput: [
    { kind: 'edit', artifactId: 'text 0', version: 'original', notes: [{ number: 1.5, text: 'text 1', board: 1.5, boardTitle: 'text 2', selector: 'text 3', elementText: 'text 4', rect: { x: 1.5, y: 1.5, width: 1.5, height: 1.5 }, drawn: [{ x: 1.5, y: 1.5, width: 1.5, height: 1.5 }], boardSize: { width: 1.5, height: 1.5 }, version: 'original' }], images: [{ number: 1.5, path: 'text 5' }], capturePngBase64: 'text 6' },
    { kind: 'notes', artifactId: 'text 7', version: 0, notes: [] },
  ] satisfies ArtifactSendInput[],
  ArtifactSendResult: [
    { outcome: 'held', sessionId: 'text 8', imagesNotSent: [1.5] },
    { outcome: 'sent', sessionId: null },
  ] satisfies ArtifactSendResult[],
  ArtifactImportFileInput: [
    { fileName: 'text 9', sourcePath: 'text 0', importId: 'text 1' },
    { fileName: 'text 2', sourcePath: 'text 3' },
    { fileName: 'text 4', dataBase64: 'text 5' },
    { fileName: 'text 6', dataBase64: 'text 7' },
  ] satisfies ArtifactImportFileInput[],
  ArtifactImportProgress: [
    { importId: 'text 8', sentBytes: 1.5, totalBytes: 1.5 },
    { importId: 'text 9', sentBytes: 0, totalBytes: 0 },
  ] satisfies ArtifactImportProgress[],
  ArtifactsPlace: [
    { artifactId: 'text 0', x: 1.5, y: 1.5, zoom: 1.5, fit: 'view' },
    { artifactId: 'text 1', x: 0, y: 0, zoom: 0 },
  ] satisfies ArtifactsPlace[],
  LocalArtifactsChangedEventShows: [
    { version: 'original' },
    { version: 0 },
  ] satisfies NonNullable<LocalArtifactsChangedEvent['shows']>[],
  LocalArtifactsChangedEvent: [
    { projectId: 'text 2', taskId: 'text 3', artifactId: 'text 4', version: 1.5, closes: true, opens: true, shows: { version: 'original' } },
    { projectId: 'text 5', taskId: 'text 6', artifactId: null, version: null },
  ] satisfies LocalArtifactsChangedEvent[],
  ArtifactPublishing: [
    { artifactId: 'text 7', version: 1.5 },
    { artifactId: 'text 8', version: 0 },
  ] satisfies ArtifactPublishing[],
  ArtifactPublishEndedEvent: [
    { projectId: 'text 9', taskId: 'text 0', artifactId: 'text 1', version: 1.5, artifactName: 'text 2', taskTitle: 'text 3', buttonShown: true, outcome: 'failed', url: 'text 4', failure: 'not-saved' },
    { projectId: 'text 5', taskId: 'text 6', artifactId: 'text 7', version: 0, artifactName: 'text 8', taskTitle: null, buttonShown: false, outcome: 'published' },
  ] satisfies ArtifactPublishEndedEvent[],
  ArtifactBuildEndedEvent: [
    { projectId: 'text 9', taskId: 'text 0', artifactId: 'text 1', sessionId: 'text 2' },
    { projectId: 'text 3', taskId: 'text 4', artifactId: 'text 5', sessionId: 'text 6' },
  ] satisfies ArtifactBuildEndedEvent[],
  TaskArtifactInput: [
    { url: 'text 7', name: 'text 8', nameFrom: 'link', accountId: 'text 9' },
    { url: 'text 0' },
  ] satisfies TaskArtifactInput[],
  TaskArtifactChangesRenameItem: [
    { url: 'text 1', name: 'text 2' },
    { url: 'text 3', name: null },
  ] satisfies NonNullable<TaskArtifactChanges['rename']>[number][],
  TaskArtifactChanges: [
    { add: [{ url: 'text 4', name: 'text 5', nameFrom: 'link', accountId: 'text 6' }], source: 'detected', remove: ['text 7'], rename: [{ url: 'text 8', name: 'text 9' }] },
    {  },
  ] satisfies TaskArtifactChanges[],
  ViewerVersionRef: [
    1.5,
    0,
    'original',
  ] satisfies ViewerVersionRef[],
  ViewerRect: [
    { x: 1.5, y: 1.5, width: 1.5, height: 1.5 },
    { x: 0, y: 0, width: 0, height: 0 },
  ] satisfies ViewerRect[],
  ArtifactPickedElement: [
    { selector: 'text 0', text: 'text 1', rect: { x: 1.5, y: 1.5, width: 1.5, height: 1.5 } },
    { selector: 'text 2', text: 'text 3', rect: { x: 0, y: 0, width: 0, height: 0 } },
  ] satisfies ArtifactPickedElement[],
};

export const values = {
  TaskArtifactSource: Object.keys({ user: true, agent: true, publish: true, detected: true } satisfies Record<TaskArtifactSource, true>),
  TaskArtifactNameFrom: Object.keys({ publish: true, borrowed: true, link: true } satisfies Record<TaskArtifactNameFrom, true>),
  LocalArtifactKind: Object.keys({ page: true, canvas: true } satisfies Record<LocalArtifactKind, true>),
  LocalArtifactOriginalKind: Object.keys({ web: true, claude: true, figma: true, pdf: true, image: true, video: true, audio: true, text: true, document: true, file: true } satisfies Record<LocalArtifactOriginalKind, true>),
  ArtifactNoteSender: Object.keys({ owner: true, task_agent: true } satisfies Record<ArtifactNoteSender, true>),
  LocalArtifactPublishedForm: Object.keys({ page: true, canvas: true } satisfies Record<LocalArtifactPublishedForm, true>),
  ArtifactSendInputKind: Object.keys({ notes: true, edit: true } satisfies Record<NonNullable<ArtifactSendInput['kind']>, true>),
  ArtifactSendResultOutcome: Object.keys({ sent: true, held: true } satisfies Record<NonNullable<ArtifactSendResult['outcome']>, true>),
  ArtifactPublishFailure: Object.keys({ 'no-link': true, 'agent-exited': true, 'timed-out': true, 'not-saved': true } satisfies Record<ArtifactPublishFailure, true>),
  ArtifactPublishEndedEventOutcome: Object.keys({ published: true, failed: true } satisfies Record<NonNullable<ArtifactPublishEndedEvent['outcome']>, true>),
  ViewerVersionRefOriginal: Object.keys({ original: true } satisfies Record<Extract<ViewerVersionRef, string>, true>),
  ViewerFit: Object.keys({ width: true, view: true } satisfies Record<ViewerFit, true>),
};
