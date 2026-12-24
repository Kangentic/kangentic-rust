// First: some originals read `window` while they load, and React the page.
import './record/first';
import '../../ui-hooks/fixtures/record/page';
import body from './record/body';
import branchConfig from './record/branch-config';
import completed from './record/completed';
import git from './record/git';
import hooks from './record/hooks';
import opening from './record/opening';
import small from './record/small';
import timeline from './record/timeline';

export default { ...body, ...branchConfig, ...completed, ...git, ...hooks, ...opening, ...small, ...timeline };
