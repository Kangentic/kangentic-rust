// First: some originals read the page while they load.
import '../../../../../../../scripts/port-record-page';
import './record/worker-page';
import diffClipboard from './record/diff-clipboard';
import logic from './record/logic';
import markup from './record/markup';
import pictures from './record/pictures';

export default { ...logic, ...markup, ...pictures, ...diffClipboard };
