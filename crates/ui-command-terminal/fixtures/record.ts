import '../../../scripts/port-record-page';
import './record/scene';
import { hookRecordings } from './record/hooks';
import { logicRecordings } from './record/logic';

export default { ...logicRecordings, ...hookRecordings };
