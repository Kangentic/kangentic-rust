// First: some originals read the page while they load.
import '../../../scripts/port-record-page';
import logic from './record/logic';
import sections from './record/sections';

export default { ...logic, ...sections };
