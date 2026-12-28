// Runs the original speech engines on real models and clips, and writes what they said to speech-text.json.
//
//   node crates/main/transcription/fixtures/record-speech.mjs
//
// scripts/port-record.mjs cannot do this: it keeps the original off the disk, and a native addon has
// to read its model. This stays JavaScript because the originals and the addon only run in Node. It
// reads the models scripts/smoke-dictation.mjs downloads, and skips one that is not there.
import { spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import Module from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import esbuild from 'esbuild';

const FRAME_SAMPLES = 320;
const KEPT_BYTES = 4096;
const AT_ONCE = 3;
const ANSWER = 'recorded:';
const fixtures = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(fixtures, '..', '..', '..', '..');
const cache = process.env.KANGENTIC_SPEECH_CACHE ?? path.join(os.tmpdir(), 'kangentic-dictation-smoke');

const transducer = { encoder: 'encoder.int8.onnx', decoder: 'decoder.int8.onnx', joiner: 'joiner.int8.onnx', tokens: 'tokens.txt' };
const whisper = { encoder: 'encoder.int8.onnx', decoder: 'decoder.int8.onnx', tokens: 'tokens.txt' };
const moonshine = { preprocessor: 'preprocess.onnx', encoder: 'encode.int8.onnx', uncachedDecoder: 'uncached_decode.int8.onnx', cachedDecoder: 'cached_decode.int8.onnx', tokens: 'tokens.txt' };

const english = ['wav/0.wav', 'nemotron-streaming-en/1.wav', 'nemotron-3.5-streaming/en.wav'];
const german = ['nemotron-3.5-streaming/de.wav'];
const runs = [
  { engine: 'online', folder: 'streaming-zipformer', kind: 'online-transducer', files: { ...transducer, decoder: 'decoder.onnx' }, language: 'en', clips: english },
  { engine: 'online', folder: 'nemotron-streaming-en', kind: 'online-transducer', files: transducer, language: 'en', clips: english },
  { engine: 'online', folder: 'nemotron-3.5-streaming', kind: 'online-transducer', files: transducer, language: 'de', clips: german },
  { engine: 'online', folder: 'nemotron-3.5-streaming', kind: 'online-transducer', files: transducer, language: 'en', clips: ['nemotron-3.5-streaming/en.wav'] },
  { engine: 'offline', folder: 'parakeet-v3', kind: 'offline-nemo-transducer', files: transducer, language: 'en', clips: [...english, ...german] },
  { engine: 'chunked', folder: 'parakeet-v3', kind: 'offline-nemo-transducer', files: transducer, language: 'en', clips: ['wav/0.wav'] },
  { engine: 'offline', folder: 'parakeet-unified', kind: 'offline-nemo-transducer', files: transducer, language: 'en', clips: english },
  { engine: 'offline', folder: 'parakeet', kind: 'offline-nemo-transducer', files: transducer, language: 'en', clips: english },
  { engine: 'offline', folder: 'whisper-tiny', kind: 'offline-whisper', files: whisper, language: 'en', clips: english },
  { engine: 'chunked', folder: 'whisper-tiny', kind: 'offline-whisper', files: whisper, language: 'en', clips: ['wav/0.wav'] },
  { engine: 'offline', folder: 'moonshine-base', kind: 'offline-moonshine', files: moonshine, language: 'en', clips: english },
];

/** The original engine classes, bundled from src/ with the real addon left outside. */
async function originals() {
  const engine = (name) => JSON.stringify(path.join(root, 'src/main/transcription/engines', name));
  const { outputFiles } = await esbuild.build({
    stdin: {
      contents: `export { SherpaOnlineEngine } from ${engine('sherpa-online-engine')}; export { SherpaWhisperEngine } from ${engine('sherpa-whisper-engine')}; export { ChunkedOfflineEngine } from ${engine('chunked-offline-engine')};`,
      resolveDir: root,
    },
    absWorkingDir: root,
    tsconfig: path.join(root, 'tsconfig.json'),
    bundle: true,
    platform: 'node',
    format: 'cjs',
    external: ['sherpa-onnx-node'],
    write: false,
    logLevel: 'error',
  });
  const bundle = new Module(path.join(root, 'speech-originals.cjs'));
  bundle.filename = path.join(root, 'speech-originals.cjs');
  bundle.paths = Module._nodeModulePaths(root);
  bundle._compile(outputFiles[0].text, bundle.filename);
  return { online: bundle.exports.SherpaOnlineEngine, offline: bundle.exports.SherpaWhisperEngine, chunked: bundle.exports.ChunkedOfflineEngine };
}

/** The samples of a mono 16-bit WAV at 16 kHz. Another rate is resampled along straight lines, as tests/speech_text.rs does. */
function readSamples(file) {
  const bytes = fs.readFileSync(file);
  let rate = 0;
  for (let offset = 12; offset + 8 <= bytes.length;) {
    const name = bytes.toString('latin1', offset, offset + 4);
    const size = bytes.readUInt32LE(offset + 4);
    if (name === 'fmt ' && (bytes.readUInt16LE(offset + 10) !== 1 || bytes.readUInt16LE(offset + 22) !== 16)) {
      throw new Error(`${file} is not mono 16-bit`);
    }
    if (name === 'fmt ') rate = bytes.readUInt32LE(offset + 12);
    if (name === 'data') {
      const copy = new Uint8Array(bytes.subarray(offset + 8, offset + 8 + size));
      const samples = new Int16Array(copy.buffer, 0, copy.byteLength >> 1);
      if (rate === 16000) return samples;
      return Int16Array.from({ length: Math.floor((samples.length - 1) * 16000 / rate) }, (_, index) => {
        const position = index * rate / 16000;
        const before = Math.floor(position);
        return Math.trunc(samples[before] + (samples[before + 1] - samples[before]) * (position - before));
      });
    }
    offset += 8 + size + (size % 2);
  }
  throw new Error(`${file} has no sound in it`);
}

const modelOf = (run, directory) => ({
  id: run.folder,
  engineId: run.engine,
  kind: run.kind,
  paths: Object.fromEntries(Object.entries(run.files).map(([role, file]) => [role, path.join(directory, file)])),
});

/** One model on its clips, and, for two of them, on files cut short. */
async function record(run) {
  const directory = path.join(cache, run.folder);
  const files = Object.values(run.files);
  if (!files.every((file) => fs.existsSync(path.join(directory, file)))) return {};
  const Engine = (await originals())[run.engine];
  const engine = new Engine(run.language);
  await engine.load([modelOf(run, directory)]);
  const clips = [];
  for (const clip of run.clips) {
    const file = path.join(cache, clip);
    const samples = readSamples(file);
    const partials = [];
    const session = engine.createSession({ sampleRate: 16000, language: run.language, onPartial: (text) => partials.push(text) });
    for (let start = 0; start < samples.length; start += FRAME_SAMPLES) session.push(samples.subarray(start, start + FRAME_SAMPLES));
    const text = await session.finalize();
    session.dispose();
    clips.push({ clip, sha256: crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex'), partials, text });
  }
  await engine.dispose();
  const recorded = { ...run, sizes: Object.fromEntries(files.map((file) => [file, fs.statSync(path.join(directory, file)).size])), clips };
  if (!['streaming-zipformer', 'whisper-tiny'].includes(run.folder)) return { recorded };

  // A model cut short, which is what an interrupted disk leaves behind.
  const damaged = fs.mkdtempSync(path.join(os.tmpdir(), 'kangentic-speech-damaged-'));
  try {
    for (const file of files) {
      const bytes = fs.readFileSync(path.join(directory, file));
      fs.writeFileSync(path.join(damaged, file), file === run.files.encoder ? bytes.subarray(0, KEPT_BYTES) : bytes);
    }
    const error = await new Engine(run.language).load([modelOf(run, damaged)]).then(() => null, (failure) => failure);
    // The message holds the paths, so the folder of this computer is written as FOLDER.
    const folder = JSON.stringify(damaged + path.sep).slice(1, -1);
    const message = error?.message?.replaceAll(folder, 'FOLDER/') ?? null;
    return { recorded, refusal: { engine: run.engine, folder: run.folder, kind: run.kind, language: run.language, files: run.files, keptBytes: KEPT_BYTES, name: error?.name ?? null, message } };
  } finally {
    fs.rmSync(damaged, { recursive: true, force: true });
  }
}

/** Records one run in a process of its own, so several models load at once. */
function recordApart(index) {
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [fileURLToPath(import.meta.url), String(index)], { cwd: root, stdio: ['ignore', 'pipe', 'ignore'] });
    let output = '';
    child.stdout.on('data', (chunk) => { output += chunk; });
    child.on('error', reject);
    child.on('close', (code) => {
      const answer = output.split('\n').find((line) => line.startsWith(ANSWER));
      if (code !== 0 || !answer) reject(new Error(`${runs[index].engine} ${runs[index].folder} was not recorded (exit ${code})`));
      else resolve(JSON.parse(answer.slice(ANSWER.length)));
    });
  });
}

if (process.argv[2]) {
  process.stdout.write(`\n${ANSWER}${JSON.stringify(await record(runs[Number(process.argv[2])]))}\n`);
} else {
  const answers = [];
  const waiting = [...runs.keys()];
  await Promise.all(Array.from({ length: AT_ONCE }, async () => {
    for (let index = waiting.shift(); index !== undefined; index = waiting.shift()) answers[index] = await recordApart(index);
  }));
  answers.forEach(({ recorded }, index) => console.log(`${recorded ? 'recorded' : 'skipped, no model'}: ${runs[index].engine} ${runs[index].folder} ${runs[index].language}`));
  const { version } = JSON.parse(fs.readFileSync(path.join(root, 'node_modules/sherpa-onnx-node/package.json'), 'utf8'));
  const report = { library: version, frameSamples: FRAME_SAMPLES, runs: answers.flatMap(({ recorded }) => recorded ?? []), refusals: answers.flatMap(({ refusal }) => refusal ?? []) };
  const written = JSON.stringify(report, null, 1);
  if (written.includes(JSON.stringify(os.homedir()).slice(1, -1))) throw new Error('the recording holds this computer\'s home folder');
  fs.writeFileSync(path.join(fixtures, 'speech-text.json'), `${written}\n`);
}
