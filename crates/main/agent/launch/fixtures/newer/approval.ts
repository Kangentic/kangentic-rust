import type { OwnerReply } from '../../../../../../src/main/agent/shared/agent-reply';
import { judgeOwnerReplies } from '../../../../../../src/main/running-work-approval/judge-reply';
import { ASK_JOIN_WINDOW_MS, PendingAsks, type ApprovalDeed, type ApprovalTask, type PendingAsk } from '../../../../../../src/main/running-work-approval/pending-asks';
import { board, move } from './deeds';

const question = 'This resets 1 running task. Any progress will be lost.\n- Task #212\nDo you want to proceed?';
const says = (text: string, shown = question): OwnerReply => ({ kind: 'message', text, shown });
const picks = (text: string, asked = question, shown = ''): OwnerReply => ({ kind: 'answer', text, question: asked, shown });
const stops: OwnerReply = { kind: 'interrupt', shown: question };

const words = ['yes', 'Yes (Recommended)', 'YES, go ahead', 'yes, but leave #215 running', 'yes, reset #212', 'yes 212', 'yes 2121', 'yes a212b', 'no', 'No, leave them', 'nope', 'no_', 'noé', 'go ahead', 'yesterday was better', 'why #212?', '', '  \n yes \t', '\uFEFFyes', '\u0085yes', 'yeſ', 'yes\u200d', 'ye', 'é', 'n', 'NO'];
/** A yes and only words that may follow it. */
const plain = [
  'yes, reset it', 'Yes please, reset all of them.', 'yes.', 'yes!!', 'yes (ok)', 'yes sure', 'yes okay', 'yes do it', 'yes do that', 'yes do this', 'yes do so', 'yes proceed', 'yes confirm', 'yes, confirmed',
  'yes thanks', 'yes thank you', 'yes reset this', 'yes reset that', 'yes reset them', 'yes reset these', 'yes reset those', 'yes reset both', 'yes reset the task', 'yes reset the tasks', 'yes reset both tasks', 'yes reset all tasks', 'yes reset all task', 'yes reset all',
  '**Yes**', '`yes`, go\u00a0ahead', 'yes\n\nplease', 'yes, go * ahead', 'yes, o\u212A', 'Yes, Reset THE Tasks!', 'yes( please )',
];
/** A condition, a question, a change of mind, or a word that is in no list. */
const notPlain = [
  'yes... no, cancel that', 'yes, but wait for the tests', 'yes? what is lost', 'Yes\nnot #212', 'yes, reset 212', 'yes reset', 'yes reset the', 'yes reset task', 'yes reset all of', 'yes reset the board', 'yes-please', 'yes: go', 'yes; go ahead', 'yesplease', 'yes pleaseok',
  'yes go', 'yes goahead', 'yes do', 'yes do it?', 'yes \u201Cplease\u201D', 'yes "ok"', "yes, don't", 'yes\u2026', 'yes\u3002', 'yes confirming', 'yes, yes', 'yes yes', 'sure', 'ok', 'please yes', '(yes)', 'yes, delete it', 'yes \u{1F44D}', 'yes *not* this', 'yes\u0085please', 'yes, s\u0130', 'yes,\u200bplease',
];
const shown = ['Shall I rename the column?', 'Should I move #212 around?', 'This resets Task #2123.', 'Reset #212', 'preset #212', '_reset #212', 'éreset #212', 'reſet #212', '#212 will be RESETTING', '#2120 #212 reset', 'reset #212é', 'reset 212', 'reset #212#'];
const judged: [OwnerReply[], number[]][] = [
  [[], [212]],
  ...words.map((text): [OwnerReply[], number[]] => [[says(text)], [212]]),
  ...[...plain, ...notPlain].map((text): [OwnerReply[], number[]] => [[says(text)], [212]]),
  ...shown.map((text): [OwnerReply[], number[]] => [[says('yes', text)], [212]]),
  ...shown.map((text): [OwnerReply[], number[]] => [[picks('yes', text)], [212]]),
  [[says('yes'), says('wait')], [212]],
  [[says('wait'), says('yes')], [212]],
  [[says('yes'), stops], [212]],
  [[stops, says('yes')], [212]],
  [[picks('Yes', 'Which color?\nBlue'), picks('Yes'), picks('Large', 'Which size?\nLarge')], [212]],
  [[picks('Large', 'Which size?\nLarge')], [212]],
  [[picks('Yes')], [212, 214]],
  [[picks('Yes', 'Proceed?', question)], [212]],
  [[picks('yes, not 214')], [212]],
  // The boxes of the original's claude-question-box.test.ts: two questions, one, and a note added to a pick.
  [[picks('Yes', 'Which color?'), picks('No', 'This resets Task #212. Proceed?')], [212]],
  [[picks('Yes', 'Do you want to proceed?', 'This resets Task #212. Any progress will be lost.')], [212]],
  [[picks('Yes\nnot #212', 'Do you want to proceed?', 'This resets Task #212. Any progress will be lost.')], [212]],
  [[says('yes')], []],
  [[picks('yes')], []],
  [[says('yes', 'reset #0')], [0]],
];

const task = (taskId: string, displayId: number, projectId = 'home'): ApprovalTask => ({ taskId, displayId, projectId });
const one = task('t1', 212);
const two = task('t2', 214);
const other = task('m1', 212, 'mobile');
type Step =
  | { do: 'add'; session: string; conversation: string; tasks: ApprovalTask[]; at: number }
  | { do: 'find'; session: string; conversation: string; tasks: ApprovalTask[] }
  | { do: 'use'; ask: number; tasks: ApprovalTask[] }
  | { do: 'retain'; sessions: string[] }
  | { do: 'addDeed'; session: string; conversation: string; deed: ApprovalDeed; at: number }
  | { do: 'findDeed'; session: string; conversation: string; deed: ApprovalDeed }
  | { do: 'useDeed'; ask: number };
const add = (tasks: ApprovalTask[], at: number, session = 's1', conversation = 'c1'): Step => ({ do: 'add', session, conversation, tasks, at });
const addDeed = (deed: ApprovalDeed, at = 0, session = 's1', conversation = 'c1'): Step => ({ do: 'addDeed', session, conversation, deed, at });
const findDeed = (deed: ApprovalDeed, session = 's1', conversation = 'c1'): Step => ({ do: 'findDeed', session, conversation, deed });
const find = (tasks: ApprovalTask[], session = 's1', conversation = 'c1'): Step => ({ do: 'find', session, conversation, tasks });

/** Runs the steps on one set of questions. Every step answers with the question it gave, as it was then. */
const runAsks = (steps: Step[]): unknown[] => {
  const asks = new PendingAsks();
  const given: PendingAsk[] = [];
  const view = (ask: PendingAsk | null): unknown => ask && {
    ask: given.indexOf(ask), conversation: ask.agentSessionId, tasks: [...ask.tasks.values()], answered: ask.answered, lastAddedAt: ask.lastAddedAt, deed: ask.deed?.key ?? null,
  };
  const now = Date.now;
  try {
    return steps.map((step) => {
      if (step.do === 'add') {
        Date.now = () => step.at;
        const ask = asks.add(step.session, step.conversation, step.tasks);
        if (!given.includes(ask)) given.push(ask);
        return view(ask);
      }
      if (step.do === 'addDeed') {
        Date.now = () => step.at;
        const ask = asks.addDeed(step.session, step.conversation, step.deed);
        given.push(ask);
        return view(ask);
      }
      if (step.do === 'findDeed') return view(asks.findDeed(step.session, step.conversation, step.deed));
      if (step.do === 'useDeed') asks.useDeed(given[step.ask]);
      else if (step.do === 'find') return view(asks.find(step.session, step.conversation, step.tasks));
      else if (step.do === 'use') asks.use(given[step.ask], step.tasks);
      else asks.retain((session) => step.sessions.includes(session));
      return null;
    });
  } finally {
    Date.now = now;
  }
};
const askRuns: Step[][] = [
  [find([one]), add([one], 0), find([one]), find([two]), find([one, two]), find([]), find([one], 's2'), find([one], 's1', 'c2')],
  [add([one], 0), add([two], ASK_JOIN_WINDOW_MS), find([one, two]), add([task('t3', 215)], 2 * ASK_JOIN_WINDOW_MS + 1), find([one]), find([task('t3', 215)])],
  [add([one], 0), add([other], 1), find([one]), find([other]), add([two], 2), find([other, two])],
  [add([one, two], 0), { do: 'use', ask: 0, tasks: [one] }, find([one]), find([two]), add([one], 1), find([two]), { do: 'use', ask: 0, tasks: [two] }, find([two]), add([two], 2)],
  [add([one, two], 0), { do: 'use', ask: 0, tasks: [one, two] }, find([]), add([one], 1), find([])],
  [add([one, two], 0), add([one], 1), find([one, two])],
  [add([one], 0), add([one], ASK_JOIN_WINDOW_MS + 1), find([one])],
  [add([one], 0), add([two], 1, 's1', 'c2'), find([one]), find([two], 's1', 'c2')],
  [add([one], 0), add([two], 0, 's2'), { do: 'retain', sessions: ['s2'] }, find([one]), find([two], 's2')],
  [add([one], 0), { do: 'retain', sessions: [] }, { do: 'use', ask: 0, tasks: [one] }, find([one])],
  [add([], 0), add([one], 1), find([one])],
  // A deed is a question of its own, whichever came first.
  [add([one], 0), addDeed(board(), 1), add([two], 2), find([one]), find([two]), findDeed(board()), find([])],
  [addDeed(board()), findDeed(board()), findDeed(move), findDeed(board(), 's2'), findDeed(board(), 's1', 'c2'), { do: 'useDeed', ask: 0 }, findDeed(board()), addDeed(board(), 5), findDeed(board())],
  // What goes has changed, and the older yes is worth nothing.
  [addDeed(board()), addDeed(board('Bug', 3)), findDeed(board()), findDeed(board('Bug', 3))],
  // Two boards whose questions read the same.
  [addDeed(board()), addDeed(board('Bug', 2, 'board:other')), findDeed(board()), findDeed(board('Bug', 2, 'board:other'))],
  [addDeed(board()), addDeed(move), findDeed(board()), findDeed(move), { do: 'useDeed', ask: 0 }, add([one], 1), findDeed(move), find([one])],
  [addDeed(board()), addDeed(move, 1, 's1', 'c2'), findDeed(board()), findDeed(move, 's1', 'c2')],
  [addDeed(board()), { do: 'retain', sessions: [] }, { do: 'useDeed', ask: 0 }, findDeed(board())],
];

export default {
  'judge-owner-replies': { call: judgeOwnerReplies, inputs: judged },
  'pending-asks': { call: runAsks, inputs: askRuns.map((steps) => [steps]) },
};
