import '../../claude/adapter/fixtures/record/without-original-fs-starts';
import '../../../../../../src/main/git/original-fs';
import '../../claude/adapter/fixtures/record/without-original-fs-ends';
import warp from './record/warp';

export default {
  ...warp,
};
