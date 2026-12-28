// First: some originals read `window` while they load. The second one is the page `drawn` needs, so it comes last.
import '../../../hooks/fixtures/record/hooks';
import '../../../../../scripts/port-record-page';
import markup from './record/markup';
import sidebarDrop from './record/sidebar-drop';

export default { ...markup, ...sidebarDrop };
