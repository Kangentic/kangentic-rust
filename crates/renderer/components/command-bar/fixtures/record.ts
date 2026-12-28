import '../../../../../scripts/port-record-page';
import './record/scene';
import { hookRecordings } from './record/hooks';
import { logicRecordings } from './record/logic';
import { windowRecordings } from './record/windows';

export default { ...logicRecordings, ...hookRecordings, ...windowRecordings };
