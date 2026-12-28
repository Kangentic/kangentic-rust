// First: some originals read `window` while they load. The second one is the page they draw on, so it comes last.
import '../../../../hooks/fixtures/record/hooks';
import '../../../../../../scripts/port-record-page';
import automationDrafts from './record/automation-drafts';
import columnDrafts from './record/column-drafts';
import conditions from './record/conditions';

export default { ...automationDrafts, ...columnDrafts, ...conditions };
