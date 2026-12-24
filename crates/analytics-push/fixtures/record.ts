import analyticsRecordings from './record-analytics';
import { nativeCrashRecordings } from './record-native-crash';
import pushRecordings from './record-push';

export default { ...analyticsRecordings, ...nativeCrashRecordings, ...pushRecordings };
