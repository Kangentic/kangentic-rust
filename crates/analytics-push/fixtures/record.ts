import analyticsRecordings from './record-analytics';
import { nativeCrashRecordings } from './record-native-crash';
import pushRecordings from './record-push';
import transportRecordings from './record-transport';
import uploadRecordings from './record-uploads';

export default {
  ...analyticsRecordings,
  ...nativeCrashRecordings,
  ...pushRecordings,
  ...transportRecordings,
  ...uploadRecordings,
};
