// Before React, which keeps what it finds on the page while it loads.
import '../../components/dialogs/task-detail/window/fixtures/record/first';
// Then this one, so that the page of the scenes takes the place of the one it makes.
import '../../../../scripts/port-record-page';
import { bridgeRecordings } from './record/bridges';
import { gateRecordings } from './record/gate';
import { gestureRecordings } from './record/gestures';
import { markupRecordings } from './record/markup';
import { paneFocusRecordings } from './record/pane-focus';
import { placeRecordings } from './record/places';
import { pureRecordings } from './record/pure';
import { storeRecordings } from './record/store';
import { taskWindowRecordings } from './record/task-window';
import { wholeWindowRecordings } from './record/whole-window';
import { workspaceRecordings } from './record/workspaces';

export default { ...pureRecordings, ...storeRecordings, ...workspaceRecordings, ...gateRecordings, ...placeRecordings, ...bridgeRecordings, ...gestureRecordings, ...taskWindowRecordings, ...wholeWindowRecordings, ...markupRecordings, ...paneFocusRecordings };
