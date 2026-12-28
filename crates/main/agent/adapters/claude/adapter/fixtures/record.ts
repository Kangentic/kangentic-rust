import './record/without-original-fs-starts';
import '../../../../../../../src/main/git/original-fs';
import './record/without-original-fs-ends';
import accounts from './record/accounts';
import conversation from './record/conversation';
import droid from './record/droid';
import hooks from './record/hooks';
import parsers from './record/parsers';
import places from './record/places';
import publishing from './record/publishing';
import warp from './record/warp';

export default {
  ...accounts,
  ...conversation,
  ...droid,
  ...hooks,
  ...parsers,
  ...places,
  ...publishing,
  ...warp,
};
