// Records what the pull request code of 0.74.0 answers.
import './no-builtin-modules';
import gitActions from './record-git-actions';
import azure from './record-azure';
import bitbucket from './record-bitbucket';
import github from './record-github';
import gitlab from './record-gitlab';
import linking from './record-linking';
import registry from './record-registry';
import remotes from './record-remotes';
import shared from './record-shared';
import targets from './record-targets';
import task from './record-task';

export default { ...gitActions, ...azure, ...bitbucket, ...github, ...gitlab, ...linking, ...registry, ...remotes, ...shared, ...targets, ...task };
