import os from 'node:os';
import { concatInt16ToFloat32, int16ToFloat32 } from '../../../../src/main/transcription/audio/pcm';
import { buildDictationInfo, primaryModel } from '../../../../src/main/transcription/dictation-info';
import * as infos from '../../../../src/main/transcription/engines/engine-infos';
import { computeEngineKey, finalNeedsSentenceCase, listEngineInfos, selectEngine } from '../../../../src/main/transcription/engines/engine-selection';
// @ts-expect-error The recorder exposes the names an original keeps to itself.
import { RemoteOpenAiEngine, encodeWav } from '../../../../src/main/transcription/engines/remote-openai-engine';
import { buildOfflineConfig } from '../../../../src/main/transcription/engines/sherpa-whisper-engine';
// @ts-expect-error The recorder exposes the names an original keeps to itself.
import { cleanGlRenderer, detectCpuModel, windowsGpuName } from '../../../../src/main/transcription/hardware/detect-hardware';
import { selectTier } from '../../../../src/main/transcription/hardware/select-tier';
import { MODELS, finalCapableModels, getModel, liveCapableModels, modelLanguages } from '../../../../src/main/transcription/models/model-registry';
import type { DictationConfig, DictationHardwareProfile, DictationModelEngineKind } from '../../../../src/shared/types';
import { setOffMainExecutor } from '../../../../src/main/utility-process/off-main-exec';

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

// What PowerShell prints, or null for a run that failed.
const cardLists = [
  null,
  '',
  '\r\n\r\n',
  'AMD Radeon(TM) Graphics\r\nNVIDIA GeForce RTX 5090\r\n',
  'NVIDIA GeForce RTX 5090\nAMD Radeon(TM) Graphics\n',
  '  Intel(R) UHD Graphics 770  \r\n',
  'Microsoft Basic Display Adapter\r\n',
  'Microsoft Remote Display Adapter\r\nParsec Virtual Display Adapter\r\nnvidia quadro\r\n',
];
const renderers = [
  'ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro, Unspecified Version)',
  'ANGLE (NVIDIA, NVIDIA GeForce RTX 5090 (0x00002B85) Direct3D11 vs_5_0 ps_5_0, D3D11)',
  'ANGLE (Intel, Mesa Intel(R) UHD Graphics 770 (ADL-S GT1), OpenGL 4.6)',
  'ANGLE (AMD, AMD Radeon RX 7900 XTX (radeonsi, navi31), OpenGL ES 3.2)',
  'ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)',
  'ANGLE (, Nobody)',
  'ANGLE (Nobody,)',
  'ANGLE (Nobody)',
  'ANGLE (Nobody,   padded   )',
  'Mesa Intel(R) UHD Graphics 770 (ADL-S GT1)',
  'NVIDIA GeForce RTX 5090/PCIe/SSE2',
  'llvmpipe / LLVM 17',
  ' OpenGL Engine',
  '  Apple M3 Pro  ',
  'Grafikkarte \u00e9\u4e2d OpenGL',
  '',
];
const processorNames = ['AMD Ryzen 9 9950X3D 16-Core Processor          ', 'Intel(R) Core(TM) i9-14900K', 'Intel(r)  Core(tm) i7 CPU @ 2.80GHz', 'Apple M3 Pro', '(Tm) stays', '', '   ', '(R)'];

const samples = [[], [0], [1, -1, 32767, -32768, 12345, -12345]];
const frames = [[], [[]], [[1, 2, 3], [], [-32768, 32767]]];

// What a cloud endpoint can answer. JSON that goes wrong after its start is left out: Node names a position
// there, and the port has the words of its own JSON library.
const cloudBodies = [
  '{"text":"  Hello.  "}', '\uFEFF{"text":"marked"}', ' {"text":"spaced"}\n', '{}', '{"text":null}', '{"text":5}', '{"text":"a","text":"b"}', 'null', '[]', '5', '"words"', 'true',
  '', ' \r\n\t', '\uFEFF', '<html>', '<!DOCTYPE html><html><head><title>Sign in</title></head></html>', '\n  <!DOCTYPE html><html></html>', 'Not Found', 'Internal Server Error, try again later',
  'not json', 'no', 'tru', 'truth is told in many words', 'fals', '\u00a0{}', '\u00e9t\u00e9', 'undefined', 'NaN', 'Infinity', 'undefined ', '}',
  'x'.repeat(20), 'x'.repeat(21), `${' '.repeat(12)}x${' '.repeat(12)}`, `${' '.repeat(10)}x${' '.repeat(10)}`,
];

export default {
  'cloud-answer': {
    call: async (status: number, body: string) => {
      globalThis.fetch = async () => new Response(body, { status });
      const session = new RemoteOpenAiEngine({ url: 'https://speech.example/v1' }).createSession({ language: 'en' } as never);
      session.push(new Int16Array(16));
      return session.finalize();
    },
    inputs: [...cloudBodies.map((body) => [200, body]), [201, '{"text":"made"}'], [299, '{}'], [300, '{"text":"no"}'], [401, ''], [500, '{"text":"no"}']],
  },
  'int16-to-float32': { call: (pcm: number[]) => Array.from(int16ToFloat32(Int16Array.from(pcm))), inputs: samples.map((pcm) => [pcm]) },
  'concat-int16-to-float32': { call: (chunks: number[][]) => Array.from(concatInt16ToFloat32(chunks.map((chunk) => Int16Array.from(chunk)))), inputs: frames.map((chunks) => [chunks]) },
  'encode-wav': { call: (chunks: number[][]) => [...(encodeWav(chunks.map((chunk) => Int16Array.from(chunk))) as Buffer)], inputs: frames.map((chunks) => [chunks]) },
  'engine-infos': { call: () => Object.values(infos), inputs: [[]] },
  'list-engine-infos': { call: listEngineInfos, inputs: [[]] },
  models: { call: () => MODELS, inputs: [[]] },
  'live-capable-models': { call: () => liveCapableModels().map((model) => model.id), inputs: [[]] },
  'final-capable-models': { call: () => finalCapableModels().map((model) => model.id), inputs: [[]] },
  'model-languages': { call: (id: string) => { const model = getModel(id); return model ? modelLanguages(model) : null; }, inputs: [...MODELS.map((model) => [model.id]), ['gone-model'], [''], ['none']] },
  'processor-name': {
    call: (model: string) => {
      os.cpus = () => [{ model } as os.CpuInfo];
      return detectCpuModel();
    },
    inputs: processorNames.map((name) => [name]),
  },
  'windows-card-name': {
    call: async (printed: string | null, kind: DictationHardwareProfile['gpu']) => {
      setOffMainExecutor(async () => printed === null
        ? { ok: false, error: { message: 'failed', stdout: '', stderr: '' } } as never
        : { ok: true, stdout: printed, stderr: '' });
      return (await windowsGpuName(kind)) ?? null;
    },
    inputs: cardLists.flatMap((printed) => ['cuda', 'none', 'unknown'].map((kind) => [printed, kind])),
  },
  'clean-gl-renderer': { call: cleanGlRenderer, inputs: renderers.map((renderer) => [renderer]) },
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
