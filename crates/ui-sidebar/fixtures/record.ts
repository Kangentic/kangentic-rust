// First: some originals read `window` while they load. The second one is the page `drawn` needs, so it comes last.
import '../../ui-hooks/fixtures/record/hooks';
import '../../../scripts/port-record-page';
import sidebarDrop from './record/sidebar-drop';

export default { ...sidebarDrop };
