// First: some originals read `window` while they load.
import './record/page';
import accounts from './record/accounts';
import fields from './record/fields';
import focus from './record/focus';
import formats from './record/formats';
import panels from './record/panels';
import progress from './record/progress';
import sharedState from './record/shared-state';
import text from './record/text';

export default {
  ...accounts,
  ...fields,
  ...focus,
  ...formats,
  ...panels,
  ...progress,
  ...sharedState,
  ...text,
};
