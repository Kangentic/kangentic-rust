// Records what the pull request code of 0.74.0 answers.
import './no-builtin-modules';
import gitActions from './record-git-actions';
import azure from './record-azure';
import bitbucket from './record-bitbucket';
import github from './record-github';
import gitlab from './record-gitlab';
import remotes from './record-remotes';
import shared from './record-shared';
import task from './record-task';

export default { ...gitActions, ...azure, ...bitbucket, ...github, ...gitlab, ...remotes, ...shared, ...task };
