import type { CrashNotice, CrashRecord, DescriptorKind, DescriptorReading, GpuGraphicsStatus, HostMemorySample, IpcLogEntry, IpcPayloadTruncated, LogEntry, ProcessMetrics, ProjectWorktrees, RendererErrorContext, WorktreeRecord } from '../../../../../src/shared/types';

export const samples = {
  HostMemorySample: [
    { ts: 'text 2', platform: 'linux', commitLimitBytes: 1.5, commitRemainingBytes: 1.5, physicalTotalBytes: 1.5, physicalFreeBytes: 1.5, physicalAvailableBytes: 1.5, swapTotalBytes: 1.5, swapFreeBytes: 1.5, memoryPressureLevel: 1.5, memoryFreePercent: 1.5, appCommitBytes: 1.5, liveSessionCount: 1.5 },
    { ts: 'text 3', platform: 'linux', commitLimitBytes: null, commitRemainingBytes: null, physicalTotalBytes: 0, physicalFreeBytes: 0, physicalAvailableBytes: null },
    { ts: 'text 3', platform: 'linux', commitLimitBytes: null, commitRemainingBytes: null, physicalTotalBytes: 0, physicalFreeBytes: 0, physicalAvailableBytes: null, swapTotalBytes: null, swapFreeBytes: null, memoryPressureLevel: null, memoryFreePercent: null, appCommitBytes: null, liveSessionCount: null },
  ] satisfies HostMemorySample[],
  CrashNotice: [
    { kind: 'window', crashedAt: 'text 4' },
    { kind: 'app', crashedAt: null },
  ] satisfies CrashNotice[],
  GpuGraphicsStatus: [
    { softwareRendering: true, webglAvailable: true, webglFeatureStatus: 'text 5', noticePending: true },
    { softwareRendering: false, webglAvailable: false, webglFeatureStatus: 'text 6', noticePending: false },
  ] satisfies GpuGraphicsStatus[],
  RendererErrorContext: [
    { boundary: 'unhandled_rejection', panel: 'text 7' },
    { boundary: 'root' },
  ] satisfies RendererErrorContext[],
  LogEntry: [
    { ts: 'text 8', level: 'log', source: 'preload', args: ['text 9'] },
    { ts: 'text 0', level: 'error', source: 'main', args: [] },
  ] satisfies LogEntry[],
  CrashRecordVersions: [
    { kangentic: 'text 1', electron: 'text 2', node: 'text 3', chrome: 'text 4' },
    { kangentic: 'text 5', electron: 'text 6', node: 'text 7', chrome: 'text 8' },
  ] satisfies NonNullable<CrashRecord['versions']>[],
  CrashRecord: [
    { ts: 'text 9', kind: 'renderer-unhandled-rejection', source: 'gpu', message: 'text 0', stack: 'text 1', origin: 'text 2', context: { b: { any: [1, null] }, a: { any: [1, null] } }, versions: { kangentic: 'text 3', electron: 'text 4', node: 'text 5', chrome: 'text 6' } },
    { ts: 'text 7', kind: 'main-uncaught-exception', source: 'main', message: 'text 8', stack: null, origin: null, context: null, versions: { kangentic: 'text 9', electron: 'text 0', node: 'text 1', chrome: 'text 2' } },
  ] satisfies CrashRecord[],
  DescriptorReadingValue: [
    1.5,
    0,
    'full',
  ] satisfies NonNullable<DescriptorReading>[],
  DescriptorReading: [
    'full',
    null,
  ] satisfies DescriptorReading[],
  ProcessMetricsVersions: [
    { kangentic: 'text 3', electron: 'text 4', node: 'text 5', chrome: 'text 6' },
    { kangentic: 'text 7', electron: 'text 8', node: 'text 9', chrome: 'text 0' },
  ] satisfies NonNullable<ProcessMetrics['versions']>[],
  ProcessMetricsMainDescriptorTable: [
    { now: 'full', latest: 'full', peak: 'full', kinds: { socket: 1.5, pipe: 1.5, eventfd: 1.5, epoll: 1.5, inotify: 1.5, anon_other: 1.5, memfd_shm: 1.5, file: 1.5, char_device: 1.5, other: 1.5 } },
    { now: null, latest: null, peak: null, kinds: null },
  ] satisfies NonNullable<NonNullable<ProcessMetrics['main']>['descriptorTable']>[],
  ProcessMetricsMain: [
    { rssBytes: 1.5, heapTotalBytes: 1.5, heapUsedBytes: 1.5, externalBytes: 1.5, arrayBuffersBytes: 1.5, descriptorTable: { now: 'full', latest: 'full', peak: 'full', kinds: { socket: 1.5, pipe: 1.5, eventfd: 1.5, epoll: 1.5, inotify: 1.5, anon_other: 1.5, memfd_shm: 1.5, file: 1.5, char_device: 1.5, other: 1.5 } } },
    { rssBytes: 0, heapTotalBytes: 0, heapUsedBytes: 0, externalBytes: 0, arrayBuffersBytes: 0, descriptorTable: { now: null, latest: null, peak: null, kinds: null } },
  ] satisfies NonNullable<ProcessMetrics['main']>[],
  ProcessMetricsProcessCpu: [
    { percentCPUUsage: 1.5 },
    { percentCPUUsage: 0 },
  ] satisfies NonNullable<NonNullable<ProcessMetrics['processes']>[number]['cpu']>[],
  ProcessMetricsProcessMemory: [
    { workingSetSize: 1.5, peakWorkingSetSize: 1.5, privateBytes: 1.5 },
    { workingSetSize: 0, peakWorkingSetSize: 0 },
  ] satisfies NonNullable<NonNullable<ProcessMetrics['processes']>[number]['memory']>[],
  ProcessMetricsProcess: [
    { pid: 1.5, type: 'text 1', name: 'text 2', cpu: { percentCPUUsage: 1.5 }, memory: { workingSetSize: 1.5, peakWorkingSetSize: 1.5, privateBytes: 1.5 }, creationTime: 1.5 },
    { pid: 0, type: 'text 3', cpu: { percentCPUUsage: 0 }, memory: { workingSetSize: 0, peakWorkingSetSize: 0 } },
  ] satisfies NonNullable<ProcessMetrics['processes']>[number][],
  ProcessMetrics: [
    { ts: 'text 4', uptimeSec: 1.5, platform: 'linux', arch: 'text 5', versions: { kangentic: 'text 6', electron: 'text 7', node: 'text 8', chrome: 'text 9' }, main: { rssBytes: 1.5, heapTotalBytes: 1.5, heapUsedBytes: 1.5, externalBytes: 1.5, arrayBuffersBytes: 1.5, descriptorTable: { now: 'full', latest: 'full', peak: 'full', kinds: { socket: 1.5, pipe: 1.5, eventfd: 1.5, epoll: 1.5, inotify: 1.5, anon_other: 1.5, memfd_shm: 1.5, file: 1.5, char_device: 1.5, other: 1.5 } } }, processes: [{ pid: 1.5, type: 'text 0', name: 'text 1', cpu: { percentCPUUsage: 1.5 }, memory: { workingSetSize: 1.5, peakWorkingSetSize: 1.5, privateBytes: 1.5 }, creationTime: 1.5 }] },
    { ts: 'text 2', uptimeSec: 0, platform: 'linux', arch: 'text 3', versions: { kangentic: 'text 4', electron: 'text 5', node: 'text 6', chrome: 'text 7' }, main: { rssBytes: 0, heapTotalBytes: 0, heapUsedBytes: 0, externalBytes: 0, arrayBuffersBytes: 0, descriptorTable: { now: null, latest: null, peak: null, kinds: null } }, processes: [] },
  ] satisfies ProcessMetrics[],
  IpcPayloadTruncated: [
    { truncated: true, serializedChars: 1.5, atLeast: true, preview: 'text 8' },
    { truncated: true, serializedChars: 0, preview: 'text 9' },
  ] satisfies IpcPayloadTruncated[],
  IpcLogEntryArgsObject: [
    { redacted: true, channel: 'text 0' },
    { redacted: true, channel: 'text 1' },
  ] satisfies NonNullable<IpcLogEntry['args']>[],
  IpcLogEntryArgs: [
    [{ any: [1, null] }],
    [],
    { redacted: true, channel: 'text 2' },
    { redacted: true, channel: 'text 3' },
    { truncated: true, serializedChars: 1.5, atLeast: true, preview: 'text 4' },
    { truncated: true, serializedChars: 0, preview: 'text 5' },
  ] satisfies NonNullable<IpcLogEntry['args']>[],
  IpcLogEntryError: [
    { name: 'text 6', message: 'text 7' },
    { name: 'text 8', message: 'text 9' },
  ] satisfies NonNullable<IpcLogEntry['error']>[],
  IpcLogEntry: [
    { ts: 'text 0', channel: 'text 1', direction: 'out', args: { truncated: true, serializedChars: 1.5, atLeast: true, preview: 'text 2' }, result: { any: [1, null] }, durationMs: 1.5, error: { name: 'text 3', message: 'text 4' } },
    { ts: 'text 5', channel: 'text 6', args: [], durationMs: 0 },
  ] satisfies IpcLogEntry[],
  WorktreeRecord: [
    { path: 'text 7', location: 'local', localPath: 'text 8', branch: 'text 9', baseRef: 'text 0', dirty: true, commitsAhead: 1.5, commitsBehind: 1.5, lastCommitTs: 'text 1', isMainCheckout: true },
    { path: 'text 2', location: 'host', branch: null, baseRef: null, dirty: false, commitsAhead: null, commitsBehind: null, lastCommitTs: null, isMainCheckout: false },
  ] satisfies WorktreeRecord[],
  ProjectWorktrees: [
    { projectId: 'text 3', projectName: 'text 4', projectPath: 'text 5', location: 'local', shellFolder: 'text 6', worktrees: [{ path: 'text 7', location: 'local', localPath: 'text 8', branch: 'text 9', baseRef: 'text 0', dirty: true, commitsAhead: 1.5, commitsBehind: 1.5, lastCommitTs: 'text 1', isMainCheckout: true }], error: 'text 2' },
    { projectId: 'text 3', projectName: 'text 4', projectPath: 'text 5', location: 'host', worktrees: [] },
  ] satisfies ProjectWorktrees[],
};

export const values = {
  CrashNoticeKind: Object.keys({ app: true, window: true } satisfies Record<NonNullable<CrashNotice['kind']>, true>),
  RendererErrorContextBoundary: Object.keys({ root: true, panel: true, unhandled_rejection: true } satisfies Record<NonNullable<RendererErrorContext['boundary']>, true>),
  LogEntryLevel: Object.keys({ error: true, warn: true, info: true, debug: true, log: true } satisfies Record<NonNullable<LogEntry['level']>, true>),
  LogEntrySource: Object.keys({ main: true, renderer: true, preload: true } satisfies Record<NonNullable<LogEntry['source']>, true>),
  CrashRecordKind: Object.keys({ 'main-uncaught-exception': true, 'main-unhandled-rejection': true, 'render-process-gone': true, 'gpu-process-gone': true, 'preload-error': true, 'renderer-window-error': true, 'renderer-unhandled-rejection': true } satisfies Record<NonNullable<CrashRecord['kind']>, true>),
  CrashRecordSource: Object.keys({ main: true, renderer: true, preload: true, gpu: true } satisfies Record<NonNullable<CrashRecord['source']>, true>),
  DescriptorReadingValueFull: Object.keys({ full: true } satisfies Record<Extract<NonNullable<DescriptorReading>, string>, true>),
  DescriptorKind: Object.keys({ socket: true, pipe: true, eventfd: true, epoll: true, inotify: true, anon_other: true, memfd_shm: true, file: true, char_device: true, other: true } satisfies Record<DescriptorKind, true>),
  IpcLogEntryDirection: Object.keys({ in: true, out: true } satisfies Record<NonNullable<IpcLogEntry['direction']>, true>),
};
