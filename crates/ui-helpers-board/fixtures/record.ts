// First: some originals read `window` while they load.
import './record/page';
import accounts from './record/accounts';
import formats from './record/formats';
import panels from './record/panels';
import text from './record/text';

export default {
  ...accounts,
  ...formats,
  ...panels,
  ...text,
};
