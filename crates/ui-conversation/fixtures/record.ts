// The page comes first: some originals read it while they load.
import '../../../scripts/port-record-page';
import paging from './record/paging';
import rows from './record/rows';

export default { ...paging, ...rows };
