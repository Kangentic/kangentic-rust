import analyticsRecordings from './record-analytics';
import errorReportRecordings from './record-error-reports';
import { nativeCrashRecordings } from './record-native-crash';
import pushRecordings from './record-push';
import transportRecordings from './record-transport';
import uploadRecordings from './record-uploads';

export default {
  ...analyticsRecordings,
  ...errorReportRecordings,
  ...nativeCrashRecordings,
  ...pushRecordings,
  ...transportRecordings,
  ...uploadRecordings,
};
