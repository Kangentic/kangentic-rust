import facts from './record-facts';
import lag from './record-lag';
import logs from './record-logs';

export default {
  ...facts,
  ...lag,
  ...logs,
};
