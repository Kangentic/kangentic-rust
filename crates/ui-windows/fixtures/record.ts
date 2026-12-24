import { gateRecordings } from './record/gate';
import { pureRecordings } from './record/pure';
import { storeRecordings } from './record/store';
import { workspaceRecordings } from './record/workspaces';

export default { ...pureRecordings, ...storeRecordings, ...workspaceRecordings, ...gateRecordings };
