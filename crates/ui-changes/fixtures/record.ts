// First: some originals read the page while they load.
import '../../../scripts/port-record-page';
import './record/worker-page';
import logic from './record/logic';
import pictures from './record/pictures';

export default { ...logic, ...pictures };
