// What the originals answer. tests/ asks the port the same.
import { drawn } from '../../../../../../scripts/port-record-page';
import { canvas } from './record/canvas';
import { chat } from './record/chat';
import { logic } from './record/logic';
import { panels } from './record/panels';
import { scene } from './record/scene';

export default {
  ...logic(drawn),
  ...scene,
  ...canvas(drawn),
  ...panels(drawn),
  ...chat(drawn),
};
