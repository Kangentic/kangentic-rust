import approvalRing from '../../../../../../tests/fixtures/codex-0.174.0-status-approval.txt';
import deniedRing from '../../../../../../tests/fixtures/codex-0.174.0-status-denied.txt';
import questionRing from '../../../../../../tests/fixtures/codex-0.174.0-status-question.txt';
import hooksReviewRing from '../../../../../../tests/fixtures/codex-0.174.0-status-hooks-review.txt';
import hooksReviewSkippedRing from '../../../../../../tests/fixtures/codex-0.174.0-status-hooks-review-skipped.txt';
import exitWithoutTurnRing from '../../../../../../tests/fixtures/codex-0.180.0-status-exit-without-turn.txt';

import { programStatusRecords, ProgramStatusParser } from '../../../../../../src/main/agent/shared/program-status-parser';
import type { ProgramStatusParserOptions } from '../../../../../../src/main/agent/shared/program-status-parser';
import { namedStartupScreen, screenEndsWithPrompt } from '../../../../../../src/main/agent/shared/startup-screen';
import type { StartupScreenWords } from '../../../../../../src/main/agent/shared/startup-screen';
import { readTuiModelName, TuiStatusBarReader } from '../../../../../../src/main/agent/shared/tui-status-bar';
import { FINAL_LINES, FINAL_OUTPUT_TAIL_CHARACTERS, finalLinesOf, identifyLoginFailure } from '../../../../../../src/main/agent/shared/user-setup-failure';

const status = (body: string): string => `\x1b]7501;${body}\x1b\\`;
const bell = (body: string): string => `\x1b]7501;${body}\x07`;
const chunks = (text: string, size: number): string[] => Array.from({ length: Math.ceil(text.length / size) }, (_, index) => text.slice(index * size, (index + 1) * size));

interface PlainOptions { waitKinds: Record<string, string>; settledStates: string[]; ignoresRecordsWithId?: boolean; dialogScreens?: Record<string, string>; maxCarry?: number }
const codex: PlainOptions = {
  waitKinds: { permission: 'approval', question: 'question' },
  settledStates: ['clear', 'idle', 'done', 'error'],
  ignoresRecordsWithId: true,
  dialogScreens: { 'startup/hooks': 'hooks_review', 'startup/trust': 'trust_prompt' },
};
const plain: PlainOptions = { waitKinds: {}, settledStates: ['idle'], maxCarry: 30 };
const parse = (options: PlainOptions, texts: string[]) => {
  const parser = new ProgramStatusParser({
    ...options,
    waitKinds: new Map(Object.entries(options.waitKinds)),
    settledStates: new Set(options.settledStates),
    dialogScreens: options.dialogScreens && new Map(Object.entries(options.dialogScreens)),
  } as ProgramStatusParserOptions);
  return texts.map((text) => {
    const events = parser.parseTelemetry(text)?.events ?? [];
    const facts = parser.statusFacts();
    return { events, facts: { working: facts.working, lastScreen: facts.lastScreen } };
  });
};

const turn = `${status('state=idle:app=codex')}text${status('state=working:app=codex')}\x1b[31m${status('state=blocked:app=codex:kind=permission')}…${status('state=working:app=codex')}${bell('state=done')}${status('state=clear')}`;
const dialogs = `${status('state=blocked:kind=permission:id=startup/hooks')}${status('state=clear:id=startup/hooks')}${status('state=blocked:id=startup/trust')}${status('state=blocked:id=startup/update')}${status('state=blocked:id=')}${status('state=idle')}`;
const parserInputs: [PlainOptions, string[]][] = [codex, plain].flatMap((options): [PlainOptions, string[]][] => [
  [options, [turn]],
  [options, [dialogs]],
  [options, chunks(turn, 1)],
  [options, chunks(turn, 7)],
  [options, chunks(dialogs, 13)],
  [options, ['', 'plain', 'plain \x1b[32m', '\x1b', ']7501;state=blocked\x1b', '\\']],
  [options, [status('state=blocked:kind=auth'), status('state=blocked:kind=question'), status('state=something-new'), status('state=working'), status('state=working')]],
  [options, [status('state=blocked'), status('state=idle')]],
  [options, [status('state=blocked'), status('state=clear')]],
  [options, [status('state=blocked'), status('state='), status('app=codex'), status('state=error')]],
  [options, [status('state=working'), status('state=blocked:id=startup/hooks'), status('state=done')]],
  [options, [`\x1b]7501;state=blocked:app=${'x'.repeat(9)}`, 'y\x07', status('state=blocked')]],
  [options, [`\x1b]7501;state=blocked:app=${'x'.repeat(4_073)}`, '\x07']],
  [options, [`\x1b]7501;state=blocked:app=${'x'.repeat(4_074)}`, '\x07']],
  [options, [`\x1b]7501;state=blocked:app=${'é🚀'.repeat(2)}`, '\x07']],
]);

const records = ['', 'plain \x1b[32m', '\x1b]7501;state=blocked', turn, dialogs, bell('a=b=c:=x:d:e=:a=2'), bell('') + status('x=1'), `${bell('a=1')}\x1b]7501;b=2`, '\x1b]7501;a=1\x1b\\\x07', '\x1b]7501;a=1\x07\x1b\\'];

const esc = '\x1b[31m';
const outputs = [
  '', '\n\n', 'one\ntwo\r\nthree\rfour', `${esc}Error:\x1b[0m not logged in\n  \n\tPlease run login \n`, Array.from({ length: 20 }, (_, index) => `line ${index}`).join('\n'),
  `early\n${'x'.repeat(FINAL_OUTPUT_TAIL_CHARACTERS - 1)}`, `🚀${'x'.repeat(FINAL_OUTPUT_TAIL_CHARACTERS - 1)}`, 'a\x1b[5Cb\x1b[2;1Hc', 'é 🚀\n\uFEFF', 'Not Logged In', 'login\nplease log in\nPlease run login again',
];

const screens: StartupScreenWords[] = [
  { screen: 'bypass_warning', words: ['WARNING: Claude', 'Yes, I accept'] },
  { screen: 'trust_prompt', words: ['Do you trust', 'Yes', 'No'] },
  { screen: 'hooks_review', words: ['Do you trust'] },
  { screen: 'sign_in', words: ['Sign in É'] },
];
const shown = [
  '', 'Do you trust this folder?\n1. Yes\n2. No', 'Do you trust this folder?\n2. No\n1. Yes', 'Do\x1b[1Cyou\x1b[1Ctrust\x1b[1Cthis?', 'WARNING: Claude Code\nNo, exit\nYes, I accept', 'Do you trust?\nYes No\nWARNING: claude\nyes, i ACCEPT', 'WARNING: Claude Yes, I accept\nDo you trust? Yes\nNo', 'WARNING: Claude Yes, I accept WARNING: Claude', 'sign IN é', `Do you trust${'x'.repeat(20_000)}`, 'Do you trust Yes No ',
];
const prompts = [['Do you trust', 'Yes', 'No'], ['Do you trust'], ['a a', 'a']];

const bar = (model: string, percent: string): string => `${model} · ${percent}%`;
const barInputs: string[][] = [
  [], [''], ['no bar'], [bar('GPT 5.2', '12')], [bar('GPT 5.2', '12'), bar('GPT 5.2', '12'), bar('GPT 5.2', '13')], [bar('Composer 2', '7.5')], [bar('Auto', '100.4')], [bar('Auto', '9'.repeat(400))], ['· 5 %'], ['Auto·5%'], ['Auto \u00B7\u00A05\u00A0%'],
  ['Auto · 5', '%'], ['Auto · 5', '0%'], ['Au', 'to · 5%'], ['Auto · 5%', ' x', ' y'], [`${'z'.repeat(70)}Auto`, ' · 5%'], [`${'z '.repeat(40)}`, 'Auto · 5%'], [`${'z '.repeat(40)}\nAuto`, ' · 5%'], [`${'🚀'.repeat(32)}x`, 'Auto · 5%'], [`${'🚀'.repeat(31)}x`, 'Auto · 5%'],
  ['a · 5% b · 6%'], ['a · 5%\nLine\rGrok 4.1 Fast · 6% more'], [`${esc}Grok\x1b[0m 4 \x1b[2m·\x1b[0m 3%`], ['one two three four five six · 1%'], ['1 2 · 1%'], ['4.5 Opus · 1%'], ['end. Opus · 1%'], ['Opus. · 1%'], ['/path Opus (high) · 1%'], ['Opus! · 1%'], [`${'a'.repeat(48)} · 1%`], [`${'a'.repeat(49)} · 1%`], ['é Opus-4.1+x · 1%'], ['Opus é · 1%'], ['> · 1%'], ['Auto · 5.%'], ['Auto · .5%'], ['Auto · ٣%'],
  ['The tests are 50% done.'], ['Composer 2 - 50% of the tests pass'],
];

export default {
  'program-status-records': { call: programStatusRecords, inputs: records.map((text) => [text]) },
  'program-status-parser': { call: parse, inputs: parserInputs, now: '2026-12-24T03:00:00.000Z' },
  'final-lines-of': { call: finalLinesOf, inputs: [...outputs.map((output) => [output, FINAL_LINES]), [outputs[4], 1], [outputs[4], 1e9], [outputs[4], 0]] },
  'identify-login-failure': { call: (output: string) => identifyLoginFailure(output, [/log(?:ged)? in/i, /run login$/]), inputs: outputs.map((output) => [output]) },
  'named-startup-screen': { call: namedStartupScreen, inputs: [...shown.map((output) => [output, screens]), [shown[1], []]] },
  'screen-ends-with-prompt': { call: screenEndsWithPrompt, inputs: [...shown, 'a a a', 'a a', 'x'].flatMap((screen) => prompts.map((words) => [screen, words])) },
  'tui-status-bar': {
    call: (texts: string[]) => {
      const reader = new TuiStatusBarReader();
      return texts.map((text) => reader.read(text));
    },
    inputs: barInputs.map((texts) => [texts]),
  },
  'read-tui-model-name': {
    call: (before: string, cut: boolean, noise: string | null) => readTuiModelName(`${before}· 5%`, before.length, cut, noise === null ? undefined : new RegExp(noise)),
    inputs: [['', false, null], ['Grok 4 high ', false, null], ['Grok 4 high ', false, ' high$'], ['Grok 4 ', true, null], ['x\nGrok 4 ', true, null], ['x! Grok 4 ', true, null], ['high', false, 'high$']],
  },
  'terminal-limits': { call: () => [FINAL_OUTPUT_TAIL_CHARACTERS, FINAL_LINES], inputs: [[]] },
  'codex-status-rings': {
    call: (text: string) => ({ records: programStatusRecords(text), last: parse(codex, [text]) }),
    now: '2026-12-24T03:00:00.000Z',
    inputs: [approvalRing, deniedRing, questionRing, hooksReviewRing, hooksReviewSkippedRing, exitWithoutTurnRing].map((ring) => [ring]),
  },
};
