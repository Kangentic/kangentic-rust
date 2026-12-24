// First: some originals read `window` while they load.
import '../../ui-hooks/fixtures/record/page';
import opening from './record/opening';
import small from './record/small';
import timeline from './record/timeline';

export default { ...opening, ...small, ...timeline };
