// What the desktop app answers since it changed after 0.74.0. Recorded from a clone of its repo.
// A program that ends well and prints nothing did not answer.
import recorded from '../record';

const calls: Array<[string, object]> = [
  ['byBranch', { cwd: '/repo', branch: 'fix' }], ['byNumber', { cwd: '/repo', number: 31 }], ['byCommit', { cwd: '/repo', commit: 'abc' }], ['checks', { cwd: '/repo', number: 784 }], ['issue', { repository: 'acme/web', issue: '12' }],
];

export default {
  'github-empty-answers': { ...recorded['github-pull-requests'], inputs: calls.flatMap(([method, given]) => ['', '\n'].map((answer) => [method, given, [answer]])) },
};
