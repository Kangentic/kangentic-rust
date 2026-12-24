import './record/without-original-fs-starts';
import '../../../src/main/git/original-fs';
import './record/without-original-fs-ends';
import conversation from './record/conversation';
import hooks from './record/hooks';
import parsers from './record/parsers';
import places from './record/places';
import publishing from './record/publishing';

export default {
  ...conversation,
  ...hooks,
  ...parsers,
  ...places,
  ...publishing,
};
