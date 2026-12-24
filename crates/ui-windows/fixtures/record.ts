import { bridgeRecordings } from './record/bridges';
import { gateRecordings } from './record/gate';
import { gestureRecordings } from './record/gestures';
import { placeRecordings } from './record/places';
import { pureRecordings } from './record/pure';
import { storeRecordings } from './record/store';
import { workspaceRecordings } from './record/workspaces';

export default { ...pureRecordings, ...storeRecordings, ...workspaceRecordings, ...gateRecordings, ...placeRecordings, ...bridgeRecordings, ...gestureRecordings };
