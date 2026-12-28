import './record/without-original-fs-starts';
import '../../../../../../../src/main/git/original-fs';
import './record/without-original-fs-ends';
import accounts from './record/accounts';
import conversation from './record/conversation';
import hooks from './record/hooks';
import parsers from './record/parsers';
import places from './record/places';
import publishing from './record/publishing';

export default {
  ...accounts,
  ...conversation,
  ...hooks,
  ...parsers,
  ...places,
  ...publishing,
};
