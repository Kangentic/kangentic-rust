// What the desktop app answers since it changed after 0.74.0. Recorded from a clone of its repo.
// A program that ends well and prints nothing did not answer.
import recorded from '../record';

const steps = [
  ['byBranch', 'my org', 'My Project', 'my-repo', 'fix/one'], ['byNumber', 'o', '1'], ['byCommit', 'my-org', 'My & Project', 'my repo', 'abcdef1'], ['prTitle', 'my org', '31'], ['workItemTitle', 'o', '7'],
];

export default {
  'azure-empty-answers': { ...recorded['azure-titles'], inputs: steps.flatMap((step) => ['', '\r\n'].map((answer) => [[step], [answer]])) },
};
