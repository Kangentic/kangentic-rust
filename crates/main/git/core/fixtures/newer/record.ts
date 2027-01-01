// What the desktop app answers since it changed after 0.74.0. Recorded from a clone of its repo.
import { isKangenticWorktreeFolder } from '../../../../../../src/main/git/task-worktree-folder';

const OURS = ['7', '1552', '007', '7-1a2b3c4d', '7-12345678', 'fix-login-1a2b3c4d', 'task-aaaa1111', 'Feature-Login-aaaa1111', '-aaaa1111', '20261230-aaaa1111'];
const SOMEBODYS = [
  '', 'spike', 'fix-login', '1552-review', 'spike-20261230', 'fix_login-aaaa1111', 'fix.login-aaaa1111', 'aaaa1111', '-aaaa1111x', '7-', '7-1A2B3C4D', '7-1a2b3c4',
  '7-1a2b3c4d5', '7-1a2b3c4g', '-12345678', ' 7', '7\n', '\u0663', '\uff17', 'caf\u00e9-aaaa1111', 'fix login-aaaa1111', 'spare_0a1b2c3d', 'fix-login-AAAA1111', 'fix-aaaa1111\n',
];

export default {
  'is-kangentic-worktree-folder': { call: isKangenticWorktreeFolder, inputs: [...OURS, ...SOMEBODYS].map((name) => [name]) },
};
