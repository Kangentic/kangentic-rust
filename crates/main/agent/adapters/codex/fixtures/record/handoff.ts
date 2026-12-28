import { buildSessionHistoryReference } from '../../../../../../../src/main/agent/handoff/session-history-reference';
import { cleanTranscriptForHandoff, filterNoiseLines, finalizeTranscript } from '../../../../../../../src/main/agent/handoff/transcript-cleanup';
import { cleanAiderTranscript } from '../../../../../../../src/main/agent/adapters/aider/transcript-cleanup';
import { each } from './disk';

const agents = ['claude', 'gemini', 'codex', 'aider', 'kimi', 'droid', 'grok', 'antigravity', 'goose', 'kilo', 'qwen', 'opencode', 'cursor', 'constructor', '', 'a<b>&"c'];

const furniture = [
  '──────────', '─────────', '----------', '---------- title', '- item', '│ text │', '│   │', '╭──╮', ' | - ', '-', '', '   ', '\u00a0│', '\u0085│',
  'PS C:\\Users\\dev> dir', 'PS  Z:\\', 'PS c:\\', ' PS C:\\', '$ C:\\x\\claude.EXE --flag', '$ claude.exe  --x', '$ claude.Exe --x', '$ a.cmd --', '$ a.cmd -x', '$ ls',
  '& "C:\\Program Files\\x.cmd" --a', '"C:/x.exe" --a', 'C:\\x.exe" --', '  &  C:\\x.EXE" --y', 'C:\\x.exe --a', '& "/x.exe" --a',
  'Press Ctrl-C again to exit', 'now Press CtrlC again to exit.', 'Press Ctrl  C again to exit', 'Press Ctrl\u2028C again to exit', 'Resume this session with:', ' Resume this session with:', '❯', '❯ ', '› \t', '>', '> x', '❯❯', 'plain', 'caf\u00e9 🙂', 'a\r', '\r',
];

const texts = [
  '', ' ', '\n\n\n', 'one', 'one\n\n\n\ntwo', 'a\n\nb\n\na', 'a\n\nb\n\nb\n\nb', 'a b c\n\nb', 'a\n\nx\n\nb\n\na', 'a\n\n \n\nb', 'b\n\na\n\n  \n\n', 'a\n\n a \n\n\n a', 'long text here\n\ntext', '\n\na\n\na', 'a\n\n\n\n\n\nb\n\n\n\na', '\ufeffa\n\nb\ufeff', '\u0085a', 'é\n\n🙂é\n\n🙂', 'a\r\n\r\nb\r\n\r\na', 'one\ntwo\n\ntwo\n\none',
];

const aiderScreens = [
  ...texts,
  'aider> Fix the bug\nTokens: 1,234 sent, 567 received\nI found the issue in main.ts and fixed it.',
  'aider> Update the API\nRepo-map: using 1024 tokens\nAdded src/api.ts to the chat\nDropped src/old.ts from the chat\nI updated the API endpoints.',
  'aider> Refactor the module\nGit repo: .git with 150 files\nApplied edit to src/module.ts\nCommit a1b2c3d Refactor module\nCommit a1b2 no\nThe module has been refactored.',
  'aider v0.50.1\nModel: claude-3.5-sonnet\nMain Model: x\nWeak model: claude-3-haiku\nmodel: y\naider> Fix the tests\nTests are now passing.',
  'Main model: claude-3-5-sonnet with diff edit format, prompt cache\nEditor model: claude-3-haiku with whole edit format\nask> What does this code do?\nIt implements a REST API.',
  'Warning: something happened\nAider v0.51.0 is available\naider> Do the thing\nDone.',
  'aider>  \naider> Fix it\n>\narchitect>\nask>\nFixed.', 'architect> Design the new feature\nHere is the design.', 'aider> First\nFirst answer.\n  > Second question\n\n\n\nSecond answer.\n\nSecond answer.',
  'Tokens: 100 sent, 50 received\nModel: gpt-4\naider v0.50.1', 'Some standalone content without any prompts.', 'aider> Fix it\n$0.05\n$0.05 total\nCost: $0.05 total\nTokens remaining: 5\nRunning Lint now\nLinter output: x\nUse /help <question>\nUse /helpful\nFiles in chat: a\nDone fixing.',
  'aider> a\r\nTokens: 5\r\n$1.0\r\n\r\n\r\n\r\nb\r\n', '\u00a0aider> spaced\nx',
];

export default {
  'session-history-reference': {
    call: buildSessionHistoryReference,
    inputs: agents.flatMap((sourceAgent) => [[{ sourceAgent, sessionFilePath: '/home/dev/a <b>.jsonl', targetHasMcpAccess: true }], [{ sourceAgent, sessionFilePath: null, targetHasMcpAccess: false }]]) as [Parameters<typeof buildSessionHistoryReference>[0]][],
  },
  'filter-noise-lines': { call: (lines: string[], patterns: string[]) => filterNoiseLines(lines, patterns.map((pattern) => new RegExp(pattern))), inputs: [[furniture, []], [furniture, ['^plain$', 'é']]] as [string[], string[]][] },
  'finalize-transcript': { call: finalizeTranscript, inputs: each(texts) },
  'clean-aider-transcript': { call: cleanAiderTranscript, inputs: each(aiderScreens) },
  'clean-transcript-for-handoff': {
    call: cleanTranscriptForHandoff,
    inputs: ['aider', 'codex', 'another', '', 'Aider'].flatMap((agent) => ['', ' \n', 'Tokens: 500 sent\naider> Fix the bug\nBug is fixed.\n\nBug is fixed.'].map((text) => [text, agent])) as [string, string][],
  },
};
