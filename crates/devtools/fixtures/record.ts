import './no-builtin-modules';
import lag from './record-lag';
import preview from './record-preview';
import scrollLatency from './record-scroll-latency';
import seeds from './record-seeds';
import server from './record-server';
import terminal from './record-terminal';

export default {
  ...lag,
  ...preview,
  ...scrollLatency,
  ...seeds,
  ...server,
  ...terminal,
};
