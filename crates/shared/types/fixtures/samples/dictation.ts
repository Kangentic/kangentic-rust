import type { DictationMode } from '../../../../../src/shared/dictation/dictation-presets';
import type { ModelLicenseId } from '../../../../../src/shared/dictation/model-licenses';
import type { DictationAccuracyLabel, DictationEngineId, DictationEngineInfo, DictationEngineMode, DictationEngineTier, DictationHardwareProfile, DictationHoldEndReason, DictationHoldTrace, DictationInfo, DictationMicPermission, DictationModelEngineKind, DictationModelOption, DictationModelProgress, DictationRemoteEndpoint, DictationStartOptions, DictationStartOutcome, DictationStartRefusal, DictationStartResult } from '../../../../../src/shared/types';

export const samples = {
  DictationEngineInfo: [
    { id: 'chunked-offline', displayName: 'text 8', streaming: true, punctuation: true, license: 'text 9', requiresModelDownload: true },
    { id: 'stub', displayName: 'text 0', streaming: false, punctuation: false, license: 'text 1', requiresModelDownload: false },
  ] satisfies DictationEngineInfo[],
  DictationHardwareProfile: [
    { cpuModel: 'text 2', cpuCores: 1.5, totalRamGb: 1.5, hasAvx2: true, gpu: 'unknown', gpuDescription: 'text 3', platform: 'linux', arch: 'text 4' },
    { cpuModel: 'text 5', cpuCores: 0, totalRamGb: 0, hasAvx2: false, gpu: 'none', platform: 'linux', arch: 'text 6' },
  ] satisfies DictationHardwareProfile[],
  DictationRemoteEndpoint: [
    { url: 'text 7', apiKey: 'text 8', model: 'text 9' },
    {  },
  ] satisfies DictationRemoteEndpoint[],
  DictationStartOptions: [
    { engineMode: 'remote', modelId: 'text 0', liveModelId: 'text 1', mode: 'custom', language: 'text 2' },
    { engineMode: 'auto', language: 'text 3' },
    { engineMode: 'auto', modelId: null, liveModelId: null, language: 'text 3' },
  ] satisfies DictationStartOptions[],
  DictationStartResult: [
    { dictationSessionId: 'text 4', engineId: 'chunked-offline', modelId: 'text 5', needsDownload: true, sentenceCaseFinal: true },
    { dictationSessionId: 'text 6', engineId: 'stub', modelId: null, needsDownload: false, sentenceCaseFinal: false },
  ] satisfies DictationStartResult[],
  DictationStartRefusal: [
    { refused: 'other-window' },
  ] satisfies DictationStartRefusal[],
  DictationStartOutcome: [
    { dictationSessionId: 'text 7', engineId: 'chunked-offline', modelId: 'text 8', needsDownload: true, sentenceCaseFinal: true },
    { dictationSessionId: 'text 9', engineId: 'stub', modelId: null, needsDownload: false, sentenceCaseFinal: false },
    { refused: 'other-window' },
  ] satisfies DictationStartOutcome[],
  DictationModelOption: [
    { id: 'text 0', displayName: 'text 1', sizeMb: 1.5, engineKind: 'offline-cohere-transcribe', languages: ['text 2'], accuracyRank: 1.5, accuracyLabel: 'Basic accuracy', license: 'OpenMDW-1.1' },
    { id: 'text 3', displayName: 'text 4', sizeMb: 0, engineKind: 'online-transducer', languages: [], accuracyRank: 0, accuracyLabel: 'Best accuracy', license: 'Apache-2.0' },
  ] satisfies DictationModelOption[],
  DictationInfo: [
    { hardware: { cpuModel: 'text 5', cpuCores: 1.5, totalRamGb: 1.5, hasAvx2: true, gpu: 'unknown', gpuDescription: 'text 6', platform: 'linux', arch: 'text 7' }, tier: 'accurate-base', selectedEngineId: 'chunked-offline', engines: [{ id: 'chunked-offline', displayName: 'text 8', streaming: true, punctuation: true, license: 'text 9', requiresModelDownload: true }], installedModels: ['text 0'], selectedModelId: 'text 1', selectedModelSizeMb: 1.5, availableModels: [{ id: 'text 2', displayName: 'text 3', sizeMb: 1.5, engineKind: 'offline-cohere-transcribe', languages: ['text 4'], accuracyRank: 1.5, accuracyLabel: 'Basic accuracy', license: 'OpenMDW-1.1' }], liveModels: [{ id: 'text 5', displayName: 'text 6', sizeMb: 1.5, engineKind: 'offline-cohere-transcribe', languages: ['text 7'], accuracyRank: 1.5, accuracyLabel: 'Basic accuracy', license: 'OpenMDW-1.1' }], finalModels: [{ id: 'text 8', displayName: 'text 9', sizeMb: 1.5, engineKind: 'offline-cohere-transcribe', languages: ['text 0'], accuracyRank: 1.5, accuracyLabel: 'Basic accuracy', license: 'OpenMDW-1.1' }], selectedLiveModelId: 'text 1', selectedFinalModelId: 'text 2', workerUnavailable: true, workerError: 'text 3' },
    { hardware: { cpuModel: 'text 4', cpuCores: 0, totalRamGb: 0, hasAvx2: false, gpu: 'none', platform: 'linux', arch: 'text 5' }, tier: 'remote', selectedEngineId: 'stub', engines: [], installedModels: [], selectedModelId: null, selectedModelSizeMb: null, availableModels: [], liveModels: [], finalModels: [], selectedLiveModelId: null, selectedFinalModelId: null, workerUnavailable: false },
  ] satisfies DictationInfo[],
  DictationModelProgress: [
    { modelId: 'text 6', status: 'error', downloadedBytes: 1.5, totalBytes: 1.5, modelDownloadedBytes: 1.5, modelTotalBytes: 1.5, error: 'text 7' },
    { modelId: 'text 8', status: 'downloading', downloadedBytes: 0, totalBytes: 0 },
  ] satisfies DictationModelProgress[],
  DictationHoldTrace: [
    { phase: 'refused', reason: 'guest-second-press', heldMs: 1.5, buttons: 1.5, targetKind: 'input' },
    { phase: 'press', reason: null, heldMs: null, buttons: null, targetKind: null },
  ] satisfies DictationHoldTrace[],
};

export const values = {
  DictationEngineId: Object.keys({ stub: true, 'sherpa-onnx': true, 'whisper-cpp': true, 'remote-openai': true, hybrid: true, 'chunked-offline': true } satisfies Record<DictationEngineId, true>),
  DictationEngineMode: Object.keys({ auto: true, 'sherpa-onnx': true, 'whisper-cpp': true, hybrid: true, remote: true } satisfies Record<DictationEngineMode, true>),
  DictationEngineTier: Object.keys({ remote: true, 'streaming-tiny': true, 'accurate-base': true } satisfies Record<DictationEngineTier, true>),
  DictationHardwareProfileGpu: Object.keys({ none: true, cuda: true, metal: true, unknown: true } satisfies Record<NonNullable<DictationHardwareProfile['gpu']>, true>),
  DictationStartRefusalRefused: Object.keys({ 'other-window': true } satisfies Record<NonNullable<DictationStartRefusal['refused']>, true>),
  DictationModelEngineKind: Object.keys({ 'online-transducer': true, 'offline-whisper': true, 'offline-nemo-transducer': true, 'offline-moonshine': true, 'offline-cohere-transcribe': true } satisfies Record<DictationModelEngineKind, true>),
  DictationAccuracyLabel: Object.keys({ 'Best accuracy': true, 'High accuracy': true, 'Good accuracy': true, 'Fair accuracy': true, 'Basic accuracy': true } satisfies Record<DictationAccuracyLabel, true>),
  DictationModelProgressStatus: Object.keys({ downloading: true, verifying: true, done: true, error: true } satisfies Record<NonNullable<DictationModelProgress['status']>, true>),
  DictationHoldEndReason: Object.keys({ released: true, 'lifted-with-other-button': true, 'missed-release': true, pointercancel: true, 'window-blur': true, 'second-press': true, 'navigation-tap': true, 'guest-up': true, 'guest-second-press': true } satisfies Record<DictationHoldEndReason, true>),
  DictationHoldTracePhase: Object.keys({ press: true, end: true, refused: true } satisfies Record<NonNullable<DictationHoldTrace['phase']>, true>),
  DictationHoldTraceTargetKind: Object.keys({ terminal: true, input: true } satisfies Record<NonNullable<DictationHoldTrace['targetKind']>, true>),
  DictationMicPermission: Object.keys({ granted: true, denied: true, unavailable: true } satisfies Record<DictationMicPermission, true>),
  DictationMode: Object.keys({ accurate: true, balanced: true, fast: true, custom: true } satisfies Record<DictationMode, true>),
  ModelLicenseId: Object.keys({ 'Apache-2.0': true, MIT: true, 'CC-BY-4.0': true, 'NVIDIA-Open-Model-License': true, 'OpenMDW-1.1': true } satisfies Record<ModelLicenseId, true>),
};
