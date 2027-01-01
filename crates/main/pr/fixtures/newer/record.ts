// What the desktop app answers since it changed after 0.74.0. Recorded from a clone of its repo.
// A program that ends well and prints nothing did not answer.
import '../no-builtin-modules';
import '../empty-disk';
import azure from '../record-azure';
import github from '../record-github';

delete (globalThis as { portRecordFiles?: unknown }).portRecordFiles;

const AZURE = { remotes: ['git@ssh.dev.azure.com:v3/my-org/My%20Project/my-repo'], link: 'https://dev.azure.com/my-org/My%20Project/_git/my-repo/pullrequest/7', asked: 'repos pr show' };
const GITHUB = { remotes: ['https://github.com/owner/repo.git'], link: 'https://github.com/owner/repo/pull/7', asked: 'pr view 7' };
const empty = ({ remotes, link, asked }: typeof AZURE, answers: string[]) =>
  answers.map((answer) => [{ remotes, answers: [[asked, answer]] }, [['number', 7], ['number', 7, { lookupCaller: 'refresh_poll' }], ['url', link]]]);

export default {
  'azure-empty-answers': { ...azure['azure-pull-request'], inputs: empty(AZURE, ['', '\r\n']) },
  'github-empty-answers': { ...github['github-pull-request'], inputs: empty(GITHUB, ['', '\n']) },
};
