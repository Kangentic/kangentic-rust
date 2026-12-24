// First: some originals read `window` while they load.
import './record/page';
import accounts from './record/accounts';
import fields from './record/fields';
import formats from './record/formats';
import panels from './record/panels';
import sharedState from './record/shared-state';
import text from './record/text';

export default {
  ...accounts,
  ...fields,
  ...formats,
  ...panels,
  ...sharedState,
  ...text,
};
