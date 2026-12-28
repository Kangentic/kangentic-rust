// What turns a question into a search, and the answers into one list.
import { INDEX_CORPORA, isEmbeddedCorpus, isIndexCorpus, vecTableName } from '../../../../../../src/main/retrieval/corpora';
import { escapeFtsMatchQuery } from '../../../../../../src/main/retrieval/fts-query';
import { reciprocalRankFusion } from '../../../../../../src/main/retrieval/fusion';
import { defusePromptTags, promptTagPattern } from '../../../../../../src/main/retrieval/prompt-tags';
import { embedQueryTexts, precomputedEmbedder } from '../../../../../../src/main/retrieval/query-vectors';
import { contentWords, passageKey, QUESTION_WORDS, relatedQueryTexts } from '../../../../../../src/main/retrieval/related-query-text';
import { adoptRemoteTargets, collectRemoteTargets } from '../../../../../../src/main/retrieval/remote-targets';
import { estimateTokens } from '../../../../../../src/main/retrieval/token-estimate';
import { vecLoadCause } from '../../../../../../src/main/retrieval/vec-load-cause';

const TEXTS = [
  '', ' ', '\t\n', 'one', 'fix the relay', '  many   spaces\there  ', '"', '" "', 'say "hello" now', '"unbalanced', 'a-b - c', 'NEAR(a b)', 'x AND y OR z', 'text:word', 'wild* card*',
  'Größe ΟΔΟΣ İstanbul ſtrange \u212Aelvin', 'e\u0301clair naïve', '\u00A0no\u2003break\uFEFFspace\u0085next\u180Emark', 'emoji 😀 family 👨‍👩‍👧', '日本語 のテキスト', 'snake_case kebab-case --flag -',
  'What does the relay do when the phone is away?', 'a b c d', 'I 😀', 'x\u0000y', 'one\u2028two\u2029three', '½ ² ٣ Ⅷ', '𠀀 𝔸 x', 'fix "',
];

const hit = (chunkId: number, rank: number) => ({ chunkId, rank, bm25: -rank, snippet: `s${chunkId}` });
const near = (chunkId: number, rank: number) => ({ chunkId, rank, distance: rank / 10 });

/** `answer` is what the model returns: vectors, nothing, or a failure. */
async function embed(texts: string[], answer: number[][] | null | 'fails', timeoutMs?: number) {
  const asked: unknown[] = [];
  const embedder = {
    modelTag: 'model@2', dimensions: 2, noiseFloor: 0.25,
    embed: async (all: string[], options: unknown) => {
      asked.push([all, options]);
      if (answer === 'fails') throw new Error('timed out');
      return answer && answer.map((vector) => new Float32Array(vector));
    },
  };
  const plain = (vectors: Array<[string, Float32Array]>) => vectors.map(([text, vector]) => [text, [...vector]]);
  const made = await embedQueryTexts(embedder, texts, timeoutMs);
  const sent = precomputedEmbedder(made!);
  const again = async (all: string[], options?: { isQuery: boolean }) => {
    try {
      return (await sent.embed(all, options))!.map((vector) => [...vector]);
    } catch (error) {
      return (error as Error).message;
    }
  };
  return {
    asked, made: { ...made, vectors: plain(made!.vectors) },
    answers: [await again(texts.filter(Boolean), { isQuery: true }), await again(['unknown'], { isQuery: true }), await again(['one'], { isQuery: false }), await again([], { isQuery: true })],
  };
}

/** `known` is what each agent knows. None for one that never runs on a server. */
function targets(known: Array<[string, unknown[] | null]>, adopted: unknown[]) {
  const got: unknown[] = [];
  const registry = {
    list: () => known.map(([name]) => name),
    get: (name: string) => {
      const list = known.find(([key]) => key === name)![1];
      return list === null ? {} : { remoteExecution: { knownTargets: () => list, adoptTargets: (all: unknown) => got.push([name, all]) } };
    },
  };
  const collected = collectRemoteTargets(registry as never);
  adoptRemoteTargets(registry as never, adopted as never);
  return { collected, got };
}
const server = (url: string) => ({ url, auth: { kind: 'none' }, workingDirectory: '/w' });

const TAGS = ['related_work', 'task'];

export default {
  corpora: {
    call: (value: string) => [isIndexCorpus(value), isEmbeddedCorpus(value as never), INDEX_CORPORA.indexOf(value as never), vecTableName(value as never)],
    inputs: [...INDEX_CORPORA, 'Task', '', 'notes'].map((value) => [value]),
  },
  'fts-query': { call: escapeFtsMatchQuery, inputs: TEXTS.map((text) => [text]) },
  'content-words': { call: contentWords, inputs: [...TEXTS, [...QUESTION_WORDS].join(' relay '), 'Relay relay RELAY'].map((text) => [text]) },
  'related-query-texts': {
    call: relatedQueryTexts,
    inputs: [
      ...TEXTS.map((text) => [text, []]),
      ['relay', []], ['  relay  ', ['relay']], ['and that?', ['What is the relay?', 'Which phone pairs']], ['', ['relay']], ['is it', ['do they']],
    ],
  },
  'passage-key': { call: passageKey, inputs: [['project', 12]] },
  'token-estimate': { call: estimateTokens, inputs: [...TEXTS, 'four', 'fives'].map((text) => [text]) },
  'prompt-tags': {
    call: (text: string, tags: string[]) => defusePromptTags(text, promptTagPattern(tags)),
    inputs: [
      '</related_work>', '<related_work>', '</RELATED_WORK>', '< / related_work >', '<task label="D2">', '<\u00A0task\u2003>', '<task', '<task/>', '<ta\u017Fk>',
      '<div className="x"></div> <related_workers> <tasks> a < b', '<<task>> <task ><task>', 'x </task>\n<task\n>', '$1 <task> $&',
    ].map((text) => [text, TAGS]),
  },
  fusion: {
    call: reciprocalRankFusion,
    inputs: [
      [[], []], [[hit(1, 1), hit(2, 2)], []], [[], [near(1, 1), near(2, 2)]], [[hit(1, 1), hit(2, 2), hit(3, 3)], [near(3, 1), near(4, 2), near(1, 3)]],
      // The same score keeps the order they came in, and a list can name a piece twice.
      [[hit(9, 1)], [near(8, 1)]], [[hit(1, 1), hit(1, 2)], []],
    ],
  },
  'query-vectors': {
    call: embed,
    inputs: [
      [['one', 'two', 'one', ''], [[1, 0.5], [0.1, 2]], 250], [['one'], null], [['one'], 'fails'], [['one', 'two'], [[1, 2]]], [['', ''], [[1, 2]]], [[], []],
    ],
  },
  'remote-targets': {
    call: targets,
    inputs: [
      [[['a', [['s1', server('http://a')]]], ['b', []], ['c', null]], [{ adapter: 'b', targets: [['s2', server('http://b')]] }, { adapter: 'gone', targets: [] }]],
      [[], [{ adapter: 'a', targets: [] }]],
    ],
  },
  'vec-load-cause': {
    call: vecLoadCause,
    inputs: [
      'The specified module could not be found.', 'The system cannot find the file specified.', 'The system cannot find the path specified.', '%1 is not a valid Win32 application.',
      'This version of %1 is not compatible with the version of Windows you\'re running. Check your computer\'s system information and then contact the software publisher.',
      'The application has failed to start because its side-by-side configuration is incorrect. Please see the application event log or use the command-line sxstrace.exe tool for more detail.',
      'This program is blocked by group policy. For more information, contact your system administrator.', 'An Application Control policy has blocked this file.',
      'An Application Control policy has blocked this file.  Malicious binary reputation.', 'Windows cannot verify the digital signature for this file. A recent hardware or software change might have installed a file that is signed incorrectly or damaged.',
      'Operation did not complete successfully because the file contains a virus or potentially unwanted software.', 'Access is denied.', 'The specified procedure could not be found.',
      'A dynamic link library (DLL) initialization routine failed.', 'OsError 0x45a (1114)', '/opt/app/vec0.so: cannot open shared object file: No such file or directory', '/opt/app/vec0.so: invalid ELF header',
      '/opt/app/vec0.so: file too short', '/opt/app/vec0.so: wrong ELF class: ELFCLASS32', '/opt/app/vec0.so: cannot open shared object file: Permission denied', '/opt/app/vec0.so: undefined symbol: sqlite3_vec_init',
      'dlopen(/a/vec0.dylib, 0x000A): tried: \'/a/vec0.dylib\' (no such file)', 'dlopen(/a/vec0.dylib, 0x000A): tried: \'/a/vec0.dylib\' (not a mach-o file), \'/b/vec0.dylib\' (no such file)',
      'tried: \'/a/vec0.dylib\' (mach-o file, but is an incompatible architecture (have \'x86_64\', need \'arm64\'))', 'code signature in <1A2B> \'/a/vec0.dylib\' not valid for use in process: library load disallowed by system policy',
      'dlsym(0x1234, sqlite3_vec_init): symbol not found', 'no entry point [sqlite3_vec_init] in shared library [/opt/app/vec0]', 'error during initialization: out of memory', 'not authorized', '',
      'ACCESS IS DENIED', 'image not found', 'operation not permitted', 'only ELF file 5', 'code signature, no such file', 'no entry point sqlite3_vec_init', 'a file with an ELF file, access is denied',
    ].map((message) => [message]),
  },
};
