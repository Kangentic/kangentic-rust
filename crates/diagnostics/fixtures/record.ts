import facts from './record-facts';
import health from './record-health';
import lag from './record-lag';
import logs from './record-logs';

export default {
  ...facts,
  ...health,
  ...lag,
  ...logs,
};
