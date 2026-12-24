import { concatInt16ToFloat32, int16ToFloat32 } from '../../../src/main/transcription/audio/pcm';
import { buildDictationInfo, primaryModel } from '../../../src/main/transcription/dictation-info';
import * as infos from '../../../src/main/transcription/engines/engine-infos';
import { computeEngineKey, finalNeedsSentenceCase, listEngineInfos, selectEngine } from '../../../src/main/transcription/engines/engine-selection';
// @ts-expect-error The recorder exposes the names an original keeps to itself.
import { encodeWav } from '../../../src/main/transcription/engines/remote-openai-engine';
import { buildOfflineConfig } from '../../../src/main/transcription/engines/sherpa-whisper-engine';
import { selectTier } from '../../../src/main/transcription/hardware/select-tier';
import { MODELS, finalCapableModels, getModel, liveCapableModels, modelLanguages } from '../../../src/main/transcription/models/model-registry';
import type { DictationConfig, DictationHardwareProfile, DictationModelEngineKind } from '../../../src/shared/types';

const strong: DictationHardwareProfile = { cpuModel: 'Test CPU 8-Core', cpuCores: 8, totalRamGb: 16, hasAvx2: false, gpu: 'none', gpuDescription: 'A card', platform: 'linux', arch: 'x64' };
const weak: DictationHardwareProfile = { ...strong, cpuCores: 2 };

const profiles: DictationHardwareProfile[] = [
  strong,
  weak,
  { ...strong, cpuCores: 3 },
  { ...strong, cpuCores: 4 },
  { ...strong, cpuCores: 4, totalRamGb: 3.9 },
  { ...strong, cpuCores: 4, totalRamGb: 4 },
  { ...weak, gpu: 'cuda' },
  { ...weak, totalRamGb: 2, gpu: 'metal' },
  { ...weak, gpu: 'unknown' },
  { ...strong, cpuCores: 0, totalRamGb: 0 },
];

// Settings as a file can hold them, unknown values included.
const configs = [
  {},
  { mode: 'accurate' },
  { mode: 'balanced' },
  { mode: 'fast' },
  { mode: 'custom' },
  { mode: 'from-the-future' },
  ...['en', 'de', 'uk', 'zh', 'ja', 'tr', 'xx', ''].flatMap((language) => [
    { language },
    { language, mode: 'accurate' },
    { language, mode: 'balanced' },
    { language, mode: 'fast' },
    { language, engineMode: 'remote' },
  ]),
  ...['none', 'streaming-zipformer-en', 'nemotron-3.5-streaming-0.6b', 'parakeet-tdt-0.6b-v3', 'whisper-base-multi', 'gone-model', ''].flatMap((liveModelId) =>
    ['none', 'parakeet-tdt-0.6b-v3', 'cohere-transcribe-2b', 'whisper-small-multi', 'moonshine-base-en', 'gone-model', null].map((modelId) => ({ mode: 'custom', liveModelId, modelId }))),
  { mode: 'custom', language: 'de', liveModelId: 'streaming-zipformer-en', modelId: 'parakeet-tdt-0.6b-v3' },
  { mode: 'custom', language: 'de', liveModelId: 'nemotron-3.5-streaming-0.6b', modelId: 'parakeet-tdt-0.6b-v3' },
  { mode: 'custom', language: 'ko', liveModelId: 'none', modelId: 'cohere-transcribe-2b' },
  { mode: 'custom', language: 'de', liveModelId: 'none', modelId: 'none' },
  { engineMode: 'remote', mode: 'custom', liveModelId: 'none' },
  { engineMode: 'remote', remote: { url: 'https://speech.example/v1', apiKey: 'key', model: 'whisper-1' } },
  { engineMode: 'hybrid', remote: { url: 'https://speech.example/v1' } },
  { engineMode: 'from-the-future' },
  { liveModelId: null, modelId: null },
] as unknown as DictationConfig[];

const resolved = (kind: DictationModelEngineKind) => {
  const model = MODELS.find((candidate) => candidate.engineKind === kind);
  return { id: model?.id ?? '', engineId: 'hybrid', kind, paths: Object.fromEntries(Object.entries(model?.roles ?? {}).map(([role, file]) => [role, `/models/${file}`])) };
};
const kinds: DictationModelEngineKind[] = ['online-transducer', 'offline-whisper', 'offline-nemo-transducer', 'offline-moonshine', 'offline-cohere-transcribe'];

const samples = [[], [0], [1, -1, 32767, -32768, 12345, -12345]];
const frames = [[], [[]], [[1, 2, 3], [], [-32768, 32767]]];

export default {
  'int16-to-float32': { call: (pcm: number[]) => Array.from(int16ToFloat32(Int16Array.from(pcm))), inputs: samples.map((pcm) => [pcm]) },
  'concat-int16-to-float32': { call: (chunks: number[][]) => Array.from(concatInt16ToFloat32(chunks.map((chunk) => Int16Array.from(chunk)))), inputs: frames.map((chunks) => [chunks]) },
  'encode-wav': { call: (chunks: number[][]) => [...(encodeWav(chunks.map((chunk) => Int16Array.from(chunk))) as Buffer)], inputs: frames.map((chunks) => [chunks]) },
  'engine-infos': { call: () => Object.values(infos), inputs: [[]] },
  'list-engine-infos': { call: listEngineInfos, inputs: [[]] },
  models: { call: () => MODELS, inputs: [[]] },
  'live-capable-models': { call: () => liveCapableModels().map((model) => model.id), inputs: [[]] },
  'final-capable-models': { call: () => finalCapableModels().map((model) => model.id), inputs: [[]] },
  'model-languages': { call: (id: string) => { const model = getModel(id); return model ? modelLanguages(model) : null; }, inputs: [...MODELS.map((model) => [model.id]), ['gone-model'], [''], ['none']] },
  'select-tier': { call: selectTier, inputs: profiles.map((profile) => [profile]) },
  'select-engine': {
    call: (profile: DictationHardwareProfile, config: DictationConfig) => {
      const selected = selectEngine(profile, config);
      return { selected: { ...selected, models: selected.models.map((model) => model.id) }, sentenceCase: finalNeedsSentenceCase(selected), key: computeEngineKey(selected, config) };
    },
    inputs: [strong, weak].flatMap((profile) => configs.map((config) => [profile, config])),
  },
  'select-engine-whole': { call: selectEngine, inputs: [[strong, {}], [weak, {}], [strong, { engineMode: 'remote', liveModelId: 'none', mode: 'custom' }]] },
  'build-dictation-info': {
    call: (profile: DictationHardwareProfile, config: DictationConfig, installed: string[]) => ({ ...buildDictationInfo(profile, config, installed), workerUnavailable: false }),
    inputs: [
      [strong, {}, []],
      [weak, {}, ['streaming-zipformer-en']],
      [{ ...strong, gpu: 'cuda' }, { engineMode: 'remote' }, ['a', 'b']],
      [strong, { engineMode: 'remote', mode: 'custom', liveModelId: 'none' }, []],
    ],
  },
  'primary-model': { call: (ids: string[]) => primaryModel(ids.flatMap((id) => getModel(id) ?? []))?.id ?? null, inputs: [[[]], [['streaming-zipformer-en']], [['streaming-zipformer-en', 'whisper-tiny-en', 'moonshine-base-en']]] },
  'build-offline-config': { call: buildOfflineConfig, inputs: kinds.flatMap((kind) => [[resolved(kind), 'en'], [resolved(kind), 'de']]) },
};
