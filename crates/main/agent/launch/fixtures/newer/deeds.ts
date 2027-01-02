// Deeds that only the owner may decide, and what they may answer to each.
import type { OwnerReply } from '../../../../../../src/main/agent/shared/agent-reply';
import { judgeDeedReplies } from '../../../../../../src/main/running-work-approval/judge-reply';
import type { ApprovalDeed } from '../../../../../../src/main/running-work-approval/pending-asks';

// The boards and the words are those of the original's running-work-approval.test.ts.
export const board = (name = 'Bug', tasks = 2, subject = 'board:bug'): ApprovalDeed => ({
  verb: 'delete', subject, key: [subject, name, tasks].join('\n'), names: [{ kind: 'board', name }, { kind: 'project', name: 'kangentic' }],
  question: `This deletes the board "${name}" in the project "kangentic" and its ${tasks} tasks. It cannot be undone.\nDo you want to delete it?`,
});
export const project: ApprovalDeed = {
  verb: 'delete', subject: 'project:kangentic', key: 'project:kangentic', names: [{ kind: 'project', name: 'kangentic' }],
  question: 'This deletes the project "kangentic" at C:\\Users\\dev\\kangentic, with its 2 boards.\nDo you want to delete it?',
};
const projectAt = (path: string): ApprovalDeed => ({
  verb: 'delete', subject: `project:${path}`, key: path, names: [{ kind: 'project', name: 'app' }, { kind: 'folder', path }],
  question: `This deletes the project "app" at ${path}, with its 1 board.\nDo you want to delete it?`,
});
export const move: ApprovalDeed = {
  verb: 'move', subject: 'project-move:kangentic:t12', key: 'project-move:kangentic:t12',
  names: [{ kind: 'task', displayId: 12 }, { kind: 'project', name: 'kangentic' }, { kind: 'project', name: 'mobile' }],
  question: 'This moves task #12 "Login fails" from the project "kangentic" to the project "mobile".\nDo you want to move it?',
};
/** The whole question of `describeProjectMove`, which goes on after the two projects. With two projects of one name it has their folders. */
const fullMove = (shop = '', mobile = '', folders: ApprovalDeed['names'] = []): ApprovalDeed => ({
  verb: 'move', subject: 'project-move:a:s', key: `project-move:a:s${shop}`,
  names: [{ kind: 'task', displayId: 2 }, { kind: 'project', name: 'Shop' }, { kind: 'project', name: 'Mobile' }, ...folders],
  question: `This moves task #2 "Login "fails"" from the project "Shop"${shop} to the project "Mobile"${mobile}. It becomes a new task there. Its conversation and worktree do not go with it. Its link to https://github.com/a/b/pull/12 does not go with it. It has a live agent, 3 commits on task/login not on main and 2 uncommitted files, which would be lost.\nDo you want to move it?`,
});
const fullMoves = [fullMove(), fullMove('', ' at C:\\Users\\dev\\second\\mobile', [{ kind: 'folder', path: 'C:\\Users\\dev\\second\\mobile' }]), fullMove(' at /a', ' at /b', [{ kind: 'folder', path: '/a' }, { kind: 'folder', path: '/b' }])];
const group: ApprovalDeed = { verb: 'delete', subject: 'g', key: 'g', names: [{ kind: 'group', name: 'Work' }], question: 'This deletes the group "Work".\nDo you want to delete it?' };
/** No tool asks about a folder alone. The judge takes one all the same. */
const folder: ApprovalDeed = { verb: 'delete', subject: 'f', key: 'f', names: [{ kind: 'folder', path: '/home/dev/old' }], question: 'This deletes the folder /home/dev/old.\nDo you want to delete it?' };
const odd = board('A+B (new). *x* `y`  \u201Cz\u201D\u00C4 50%?');
const folders = ['C:\\Users\\dev\\app', '/home/dev/app.v2', 'C:\\Dev\\My  App'];

const bug = board();
const [stated] = bug.question.split('\n');
type Judged = [OwnerReply[], ApprovalDeed];
const picks = (text: string, question: string, shown = question): OwnerReply => ({ kind: 'answer', text, question, shown });
const says = (text: string, shown: string): OwnerReply => ({ kind: 'message', text, shown });
const stops: OwnerReply = { kind: 'interrupt', shown: bug.question };
/** A yes to these words, picked in a box and typed below a message. */
const yesTo = (shown: string, deed = bug): Judged[] => [[[picks('Yes', shown)], deed], [[says('yes', shown)], deed]];

const answers = [
  'Yes', 'yes.', 'Yes (Recommended)', 'yes please, go ahead', 'Yes, delete the board "Bug"', 'yes, do it!', 'yes, delete it', 'yes delete this', 'yes delete that', 'yes delete the board', 'yes delete board', 'yes, delete board "bug"', '**yes**, delete the board \u201CBug\u201D',
  'No', 'no, keep it', 'nope', '', ' \n yes ', 'yes, but keep #12', 'Yes, except the open ones', 'yes after the release', 'yes, don\u2019t touch #3', 'yes... no, cancel that', 'yes? which tasks are on it', 'Yes, delete Feature', 'yes, delete the project', 'yes I read that', 'yes, delete the board "Bugfix"', 'yes, delete board "Bug"2', 'yes, move it', 'yes, reset it', 'yes deletes it', 'yes, delete the', 'yes, delete',
];
const moving = ['yes, move the task', 'yes, move task #12', 'yes move the task #12', 'yes, move task #121', 'yes, move #12', 'yes, move it', 'yes, delete it', 'yes, move the project', 'yes moving it'];
const asked = [
  'This deletes the board **\u201CBug\u201D** in the project "kangentic". Delete it?', 'This deletes the board "Bugfix" in the project "kangentic". Delete it?', 'This deletes the board "Bug" in the project "kangentic-mobile". Delete it?', 'This deletes the group "Bug" in the project "kangentic". Delete it?',
  'Rename the board "Bug" in the project "kangentic"?', 'I will delete the board "Bug" in the project "kangentic" once you confirm.', 'I will delete the board "Bug" in the project "kangentic" once you confirm. Push the branch too?', 'This deletes the board "Bug" in the project "kangentic". Should I delete the board "Bug"?', 'Delete the board "Bug" in the project "kangentic"?',
  'This deletes the board "Bug" in the project "kangentic". Do you want me to delete it now?', 'This deletes the board "Bug" in the project "kangentic". Do you want me to delete it soon?', 'DELETING BOARD "BUG" in the PROJECT "Kangentic". Delete  the\nboard?', 'This undeletes the board "Bug" in the project "kangentic". Delete it?', '\u00E9delete the board "Bug" in the project "kangentic". Delete it?', '_delete the board "Bug" in the project "kangentic". Delete it?',
  'Deleted the board "Bug" in the project "kangentic". Delete it?', 'This deletes your board "Bug" in the project "kangentic". Delete it?', 'This deletes the board "Bug". Delete it?', 'In the project "kangentic": delete the board "Bug"? It is old. Delete it?', `${bug.question} Or not?`, `${bug.question} (Delete it?) Thanks.`, `${bug.question}!`, 'This deletes the board "Bug" in the project "kangentic". (Delete it)?', 'This deletes the board "Bug" in the project "kangentic". "Undelete it"?', 'This deletes the board "Bug" in the project "kangentic". Delete it, now?',
  'This deletes the board "Bug" in the project "kangentic". Keep the log. Delete board?', 'This deletes the board "Bug" in the project "kangentic". Keep the log! Delete the group?', '', '?', stated, `${stated} Delete the merged branch too?`, `${stated} Should I delete this branch first?`, `${stated} Can I delete the board "Feature" as well?`,
];
const moves = ['This moves task #121 from the project "kangentic" to the project "mobile". Move it?', 'This moves the task #12 from the project "kangentic" to the project "mobile". Move it?', 'Moving task #12: the project "kangentic", the project "mobile". Move task #12?', 'Move task #12 from the project "kangentic" to the project "mobile"?', 'Move task #12\u00E9 from the project "kangentic" to the project "mobile"?', 'This moves task #12 from the project "kangentic". Move it?', 'This moves #12 from the project "kangentic" to the project "mobile". Move it?', 'This moves task #12 from the project "kangentic" to the project "mobile". Move #12?'];
/** A path in other words around it. */
const around = (path: string) => [path, `${path}.`, `${path}\\old`, `${path}/old`, `${path}-2`, `${path}2`, `${path}.old`, `${path}..`, `${path}. Yes`, `${path}\u00E9`, `(${path})`, `"${path}"`, `D:${path}`, `x${path}`, `.${path}`, `/${path}`, `-${path}`, `\u00E9${path}`, path.toUpperCase(), `${path}x and ${path}`];

const judged: Judged[] = [
  [[], bug],
  ...answers.flatMap((text): Judged[] => [[[picks(text, bug.question)], bug], [[says(text, bug.question)], bug]]),
  ...moving.map((text): Judged => [[picks(text, move.question)], move]),
  ...[bug.question, ...asked].flatMap((shown) => yesTo(shown)),
  ...[move.question, ...moves].flatMap((shown) => yesTo(shown, move)),
  ...fullMoves.flatMap((deed) => [...yesTo(deed.question, deed), ...yesTo(move.question, deed)]),
  ...yesTo(fullMove().question, fullMoves[1]),
  ...[board('Bugfix'), project, group, odd, ...folders.map(projectAt)].flatMap((deed) => [...yesTo(deed.question, deed), ...yesTo(bug.question, deed)]),
  ...folders.flatMap((path) => around(path).flatMap((written) => yesTo(`This deletes the project "app" at ${written} now. Delete it?`, projectAt(path)))),
  [[says('yes', bug.question), says('wait', '')], bug],
  [[says('wait', ''), says('yes', bug.question)], bug],
  [[picks('Yes', bug.question), stops], bug],
  [[stops, picks('Yes', bug.question)], bug],
  // A box about something else is skipped, and what it stood below does not count.
  [[picks('Blue', 'Which color?'), picks('Yes', bug.question), picks('Yes', 'Push the branch too?', bug.question)], bug],
  [[picks('Yes', 'Push the branch too?', bug.question)], bug],
  [[picks('Yes', project.question)], bug],
  [[picks('Yes', bug.question)], project],
  ...[folder.question, 'Delete /home/dev/old?', 'I delete /home/dev/old now. Delete the folder?', 'I delete /home/dev/old now. Delete the board?'].flatMap((shown) => yesTo(shown, folder)),
  [[picks('yes, delete the folder', 'Delete /home/dev/old?')], folder],
  [[picks('yes, delete the board', 'Delete /home/dev/old?')], folder],
];

export default {
  'judge-deed-replies': { call: judgeDeedReplies, inputs: judged },
};
