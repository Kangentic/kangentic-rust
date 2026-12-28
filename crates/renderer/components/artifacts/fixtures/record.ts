// What the originals answer and draw. The tests ask the port the same, by the same names.
import { markup } from './record/markup';
import { agent } from './record/agent';
import { firstSteps } from './record/first-steps';
import { logic } from './record/logic';

export default {
  ...logic,
  ...agent,
  ...firstSteps,
  ...markup,
};
