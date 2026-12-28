import analyticsRecordings from './record-analytics';
import errorReportRecordings from './record-error-reports';
import { nativeCrashRecordings } from './record-native-crash';

export default {
  ...analyticsRecordings,
  ...errorReportRecordings,
  ...nativeCrashRecordings,
};
