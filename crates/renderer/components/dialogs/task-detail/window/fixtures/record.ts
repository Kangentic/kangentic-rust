// First: some originals read `window` while they load, and React the page.
import './record/first';
import '../../../../../hooks/fixtures/record/page';
import actions from './record/actions';
import body from './record/body';
import branchConfig from './record/branch-config';
import completed from './record/completed';
import form from './record/form';
import git from './record/git';
import header from './record/header';
import hooks from './record/hooks';
import linear from './record/linear';
import opening from './record/opening';
import small from './record/small';
import timeline from './record/timeline';
// Its inputs come from a row of random numbers that other recordings there share.
import { readableTextEntry } from '../../../../../utils/text/fixtures/record/screen-text';

export default { ...actions, ...body, ...branchConfig, ...completed, ...form, ...git, ...header, ...hooks, ...linear, ...opening, ...small, ...timeline, ...readableTextEntry };
