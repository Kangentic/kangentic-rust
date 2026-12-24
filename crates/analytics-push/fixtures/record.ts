import analyticsRecordings from './record-analytics';
import { nativeCrashRecordings } from './record-native-crash';

export default { ...analyticsRecordings, ...nativeCrashRecordings };
