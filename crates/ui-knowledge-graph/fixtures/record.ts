// What the originals answer. tests/ asks the port the same.
import { drawn } from '../../../scripts/port-record-page';
import { logic } from './record/logic';
import { scene } from './record/scene';

export default {
  ...logic(drawn),
  ...scene,
};
