// Runs the original embed worker on the real models, and writes what it answered and which tokens it saw.
//
//   node crates/main/retrieval/embedder/fixtures/record-vectors.mjs            the recordings the tests compare with
//   node crates/main/retrieval/embedder/fixtures/record-vectors.mjs --device dml   the same on the graphics card, into the cache
//
// The models are public files of about 190 MB. They go to a folder of their own under the system's temp
// folder, or to KANGENTIC_EMBEDDING_CACHE. It never reads the app's own model folder.
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { AutoTokenizer, env } from '@huggingface/transformers';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..', '..', '..', '..', '..');
const cache = process.env.KANGENTIC_EMBEDDING_CACHE ?? path.join(os.tmpdir(), 'kangentic-embedding-models');
const deviceFlag = process.argv.indexOf('--device');
const device = deviceFlag === -1 ? 'cpu' : process.argv[deviceFlag + 1];

// What `embeddingModelFiles` and the model list of the app say, without its translated labels.
const models = [
  {
    id: 'bge-small',
    hfId: 'Xenova/bge-small-en-v1.5',
    revision: 'main',
    externalData: false,
    queryPrefix: 'Represent this sentence for searching relevant passages: ',
  },
  {
    id: 'granite-r2',
    hfId: 'onnx-community/granite-embedding-english-r2-ONNX',
    revision: '2a49b9c076aa627b14bc528b36b67462808ccc23',
    externalData: true,
    queryPrefix: '',
  },
];

const mixedBatch = [
  'The disk is almost full.',
  'Free up space by deleting old worktrees and the model cache so the next build has room to write.',
  'ok',
  'const vectors = await client.embed(texts, { isQuery: false });',
  'Caf\u00e9 cr\u00e8me, na\u00efve co\u00f6peration and S\u00e3o Paulo',
  '\u691c\u7d22\u30a4\u30f3\u30c7\u30c3\u30af\u30b9\u3092\u518d\u69cb\u7bc9\u3059\u308b',
  '\u{1f680} shipped \u{1f469}\u200d\u{1f4bb} today',
  '',
];
const paragraph =
  'The board shows a card for each task. An agent works on the card in a worktree of its own, and the '
  + 'card moves on when the agent is done. ';

const runs = [
  { name: 'one short text', texts: ['The disk is almost full.'], isQuery: false },
  { name: 'a question', texts: ['how do I free up space'], isQuery: true },
  { name: 'one word as a question', texts: ['space'], isQuery: true },
  { name: 'an empty text', texts: [''], isQuery: false },
  { name: 'only spaces', texts: ['   \n\t '], isQuery: false },
  { name: 'eight texts of different length', texts: mixedBatch, isQuery: false },
  { name: 'the same texts as questions', texts: mixedBatch, isQuery: true },
  { name: 'a text past 512 tokens', texts: [paragraph.repeat(30)], isQuery: false },
  { name: 'a long text beside a short one', texts: [paragraph.repeat(30), 'ok'], isQuery: false },
];

const tokenTexts = [
  ...mixedBatch,
  ' ',
  '\n',
  'a\r\nb\rc\nd',
  'tab\tand  two spaces   three',
  `${' '.repeat(30)}thirty spaces first`,
  `${' '.repeat(4)}if (ready) {\n${' '.repeat(8)}return;\n${' '.repeat(4)}}`,
  'trailing spaces   ',
  '[CLS] in the text [SEP] and [MASK] [PAD] [UNK]',
  '[cls] lower case',
  '<|endoftext|> <|padding|> |||IP_ADDRESS||| |||EMAIL_ADDRESS||| |||PHONE_NUMBER|||',
  "it's we'll I'd they've you're I'm don't IT'S WE'LL",
  '1234567890 3.14159 1,000,000 0x1F600 v0.74.0',
  '!@#$%^&*()_+-=[]{}|;\':",./<>?`~',
  '\u00a0no-break\u00a0space',
  '\ufeffbyte order mark',
  'zero\u200bwidth\u200dand\u00adsoft hyphen',
  'line\u2028and paragraph\u2029separators\u0085next line',
  'null\u0000byte and \u0007bell and \u001b[31mcolor\u001b[0m',
  'replacement \ufffd character',
  'e\u0301 combining and \u00e9 composed, \u1e9b\u0323 and \u212b',
  '\u0130stanbul \u0131 \u039f\u03b4\u03cc\u03c2 STRASSE stra\u00dfe \ufb01le',
  '\ud55c\uad6d\uc5b4 \uac80\uc0c9 \u1112\u1161\u11ab',
  '\u0627\u0644\u0628\u062d\u062b \u05d7\u05d9\u05e4\u05d5\u05e9 \u0939\u093f\u0928\u094d\u0926\u0940 \u0e04\u0e49\u0e19\u0e2b\u0e32',
  '\u4e2d\u6587\u641c\u7d22\uff0c\u6d4b\u8bd5\u3002\u3400\u{20000}\uf900',
  '\u{1f468}\u200d\u{1f469}\u200d\u{1f467}\u200d\u{1f466} \u{1f1e9}\u{1f1ea} \u2764\ufe0f \u{1f44d}\u{1f3fd}',
  '\u2018curly\u2019 \u201cquotes\u201d \u2013 \u2014 \u2026 \u20ac \u00a3',
  '\u00b2\u00b3\u00bd \u2160\u2161 \u0661\u0662\u0663 \uff11\uff12',
  '\u{1d400}\u{1d401} \u{10ffff} \ue000 \u0378',
  'a'.repeat(99),
  'a'.repeat(100),
  'a'.repeat(101),
  `${'\u{1f600}'.repeat(60)}`,
  'supercalifragilisticexpialidocious antidisestablishmentarianism',
  'C:\\Users\\dev\\project\\src\\main.ts /home/dev/project https://example.com/a?b=c#d',
  paragraph.repeat(30),
  'a\u{20bb7}b',
  '\u{20bb7}\u{20bb7}',
  '\u039f\u0394\u039f\u03a3 \u03a3\u0391 \u03a3',
];
// Past the limit of 8192 tokens. Only its tokens: running the model on it takes gigabytes of memory.
const pastEveryLimit = 'word '.repeat(9000);

// The frozen reference has real code, prose and fifteen languages. Line ends depend on the checkout.
const readSource = (file) => fs.readFileSync(path.join(root, file), 'utf8').replaceAll('\r\n', '\n');
const sourceFiles = [
  ...fs.readdirSync(path.join(root, 'src/main/retrieval')).filter((name) => name.endsWith('.ts')).map((name) => `src/main/retrieval/${name}`),
  ...fs.readdirSync(path.join(root, 'src/locales')).filter((name) => fs.statSync(path.join(root, 'src/locales', name)).isDirectory())
    .map((locale) => `src/locales/${locale}/settings.po`),
].filter((file) => fs.existsSync(path.join(root, file))).sort();

const idsDigest = (ids) => crypto.createHash('sha256').update(ids.join(',')).digest('hex');
const vectorText = (vector) => Buffer.from(vector.buffer, vector.byteOffset, vector.byteLength).toString('base64');

async function ensureModel(model) {
  const names = ['config.json', 'tokenizer.json', 'tokenizer_config.json', 'special_tokens_map.json', 'onnx/model_quantized.onnx'];
  if (model.externalData) names.push('onnx/model_quantized.onnx_data');
  const files = {};
  for (const name of names) {
    const target = path.join(cache, model.hfId, name);
    if (!fs.existsSync(target)) {
      const response = await fetch(`https://huggingface.co/${model.hfId}/resolve/${model.revision}/${name}`);
      if (!response.ok) throw new Error(`${name} answered ${response.status}`);
      fs.mkdirSync(path.dirname(target), { recursive: true });
      fs.writeFileSync(`${target}.part`, Buffer.from(await response.arrayBuffer()));
      fs.renameSync(`${target}.part`, target);
    }
    files[name] = crypto.createHash('sha256').update(fs.readFileSync(target)).digest('hex');
  }
  return files;
}

// The worker talks to its parent through `process.parentPort`, which only Electron has.
let listener = null;
let answered = null;
process.parentPort = {
  on: (_event, callback) => { listener = callback; },
  postMessage: (message) => answered(message),
};
await import('../../../../../src/main/retrieval/embedder/embed-worker.ts');
const ask = (message) => new Promise((resolve) => {
  answered = resolve;
  listener({ data: message });
});

env.allowRemoteModels = false;
env.localModelPath = cache;

const recorded = [];
for (const model of models) {
  const files = await ensureModel(model);
  const tokenizer = await AutoTokenizer.from_pretrained(model.hfId);
  const encode = (texts) => {
    const batch = tokenizer(texts, { padding: true, truncation: true });
    const [rows, width] = batch.input_ids.dims;
    const ids = Array.from(batch.input_ids.data, Number);
    return Array.from({ length: rows }, (_, row) => ids.slice(row * width, (row + 1) * width));
  };
  const ready = await ask({
    type: 'init', modelId: model.hfId, modelDir: cache, wasmDir: '', dtype: 'q8', pooling: 'cls',
    queryPrefix: model.queryPrefix, devices: [device],
  });
  if (ready.type !== 'ready') throw new Error(JSON.stringify(ready));
  const vectors = [];
  for (const run of runs) {
    const answer = await ask({ type: 'embed', id: vectors.length + 1, texts: run.texts, isQuery: run.isQuery });
    if (answer.type !== 'result') throw new Error(JSON.stringify(answer));
    vectors.push({ ...run, vectors: answer.vectors.map(vectorText) });
  }
  const past = encode([pastEveryLimit])[0];
  recorded.push({
    model: model.id,
    device: ready.device,
    files,
    runs: vectors,
    batchIds: encode(mixedBatch),
    tokens: tokenTexts.map((text) => ({ text, ids: encode([text])[0] })),
    pastEveryLimit: { count: past.length, last: past.at(-1), digest: idsDigest(past) },
    sources: sourceFiles.map((file) => {
      const pieces = readSource(file).split('\n\n').filter((piece) => piece !== '');
      return { file, pieces: pieces.length, digest: idsDigest(pieces.flatMap((piece) => encode([piece])[0])) };
    }),
  });
}

const target = device === 'cpu' ? path.join(here, 'vectors.json') : path.join(cache, `vectors-${device}.json`);
fs.writeFileSync(target, `${JSON.stringify(recorded, null, 1)}\n`);
console.log(`${target}: ${recorded.map((entry) => `${entry.model} on ${entry.device}, ${entry.runs.length} runs, ${entry.tokens.length} texts, ${entry.sources.length} files`).join('; ')}`);
process.exit(0);
