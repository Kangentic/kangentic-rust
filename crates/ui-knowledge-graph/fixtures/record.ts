// What the originals answer. tests/ asks the port the same.
import { drawn } from '../../../scripts/port-record-page';
import { logic } from './record/logic';

export default {
  ...logic(drawn),
};
