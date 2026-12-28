import { cleanCodexTranscript } from '../../../../../../../src/main/agent/adapters/codex/transcript-cleanup';
import { stripAnsiEscapes } from '../../../../../../../src/shared/terminal/ansi-strip';
import exitSummary from '../../../../../../../tests/fixtures/codex-0.174.0-exit-summary.txt';
import { CODEX_MULTI_TURN, CODEX_REAL_TRANSCRIPT, CODEX_WITH_TOOLS } from './codex-screens';
import { each } from './disk';

const noise = [
  '• Working (5s)', '◦ Working(', '• ', '•x', '◦abc  ', '• x', 'abcdefgh', 'abcdefghi', ' a_1 ', '› Use /model', '› Use model', ' Tip: x', 'gpt-5 high · 90% left', '90%  context left', 'tab to queue', 'esc to interrupt', 'esctoint',
  '>_ OpenAI Codex (v1)', 'model: gpt-5', 'model:gpt-5', 'directory: ~', 'To continue this session, run codex', '  codex resume thr_1', '  codex resume 00000000-0000-4000-8000-000000000174 ', '  codex resume x', 'Or run codex resume and select x', 'Token usage: total=1',
  ' ↳ x', '└ x', '…  +5 lines', '… +5 rows', 'its context is at: x', 'a .kangentic/sessions/ b', 'Prior work here', 'Read this file before continuing.', "• I'll go", '• I\u2019ve gone', "• I'm here", "• I'mx here", '• i FOUND it', '• I needed it', '• Git is', '• Global x', '• Ran it', '• Running it', "• Here's what", '• Here is what',
  ' "C:/x', ' C:\\x', 'C:\\x y z', ' a.git/', ' a.github x', ' x safe.directory', ' Permission denied', ' x WARNING: y', ' git config', ' is owned by', ' branch is up to date', '</handoff>', '<a b>', ' "key" : 1', ' "Key": 1', ' { ', ' tests/x y', ' M .x y', ' ?? x y', ' ?? . y',
];
const redrawn = (times: number) => Array.from({ length: times }, () => '› Improve the docs').join('\n');
const screens = [
  CODEX_REAL_TRANSCRIPT, CODEX_WITH_TOOLS, CODEX_MULTI_TURN, stripAnsiEscapes(exitSummary), noise.join('\n'), '', '   ', '› how do I get back to a session\n\n• Run codex resume and pick it from the list.\n',
  `${redrawn(2)}\n• An answer here.`, `${redrawn(3)}\n• An answer here.`, '│ boxed text here │\n│  │\n│\n│ open box\n│ a │ b │\r\n││',
  '› one question\n• first answer here\n› two question\n• second answer here\n  goes on here', '› one question\n› two question\n• second answer here', '› one question\n• first answer here\n› one question\n• second answer here',
  '› zero question\n• zero answer\n› one question\n• first answer here\n› two question\nno answer\n› three question\n• third answer here', '• an answer with no prompt\n  goes on here\n› a question below\ntext below it',
  '• first answer alone\n• second answer alone\n› a question below\ntext below it', '› a question\n• streamed answer\n\n  1. an item\n• full answer here\n  1. an item\n  2. two items\n  1. an item\n\n', '› a question\n• full answer here\n  one item\n  two items\n one item\n\n  two items', '› a question\n•\n• \n not an answer', '› a question\n• the answer\n› a later question',
];

export default {
  'clean-codex-transcript': { call: cleanCodexTranscript, inputs: each(screens) },
};
