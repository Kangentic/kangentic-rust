// Records what the pull request code of 0.74.0 answers.
import './no-builtin-modules';
import gitActions from './record-git-actions';
import github from './record-github';
import remotes from './record-remotes';
import shared from './record-shared';
import task from './record-task';

export default { ...gitActions, ...github, ...remotes, ...shared, ...task };
