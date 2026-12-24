import './record/without-original-fs-starts';
import '../../../src/main/git/original-fs';
import './record/without-original-fs-ends';
import conversation from './record/conversation';
import parsers from './record/parsers';
import places from './record/places';

export default {
  ...conversation,
  ...parsers,
  ...places,
};
