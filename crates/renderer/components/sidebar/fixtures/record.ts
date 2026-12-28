// First: some originals read `window` while they load. The second one is the page `drawn` needs, so it comes last.
import '../../../hooks/fixtures/record/hooks';
import '../../../../../scripts/port-record-page';
import automationDrafts from './record/automation-drafts';
import columnDrafts from './record/column-drafts';
import completedTasks from './record/completed-tasks';
import conditions from './record/conditions';
import markup from './record/markup';
import sidebarDrop from './record/sidebar-drop';

export default { ...automationDrafts, ...columnDrafts, ...completedTasks, ...conditions, ...markup, ...sidebarDrop };
