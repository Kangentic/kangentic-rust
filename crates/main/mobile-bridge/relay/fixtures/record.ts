import pushRecordings from './record-push';
import transportRecordings from './record-transport';
import uploadRecordings from './record-uploads';

export default {
  ...pushRecordings,
  ...transportRecordings,
  ...uploadRecordings,
};
