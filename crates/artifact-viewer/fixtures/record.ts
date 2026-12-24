import { mathRecordings } from './record/math';
import { viewerRecordings } from './record/viewer';
import { bridgeRecordings } from './record/bridge';

export default {
  ...mathRecordings,
  ...viewerRecordings,
  ...bridgeRecordings,
};
