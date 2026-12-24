import artifacts from './record-artifacts';
import designer from './record-designer';
import facts from './record-facts';
import health from './record-health';
import lag from './record-lag';
import logs from './record-logs';
import pictures from './record-pictures';

export default {
  ...artifacts,
  ...designer,
  ...facts,
  ...health,
  ...lag,
  ...logs,
  ...pictures,
};
