import lag from './record-lag';
import preview from './record-preview';
import scrollLatency from './record-scroll-latency';
import terminal from './record-terminal';

export default {
  ...lag,
  ...preview,
  ...scrollLatency,
  ...terminal,
};
