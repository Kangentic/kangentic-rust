import './record/window';
import { playOn, startOf, type Part, type Scenario } from './record/stage';
import { smallScenarios, smallStores } from './record/small-stores';

const parts: Record<string, Part> = { ...smallStores };
const scenarios: Record<string, Scenario[]> = { ...smallScenarios };

export default {
  'start-state': { call: startOf(parts), inputs: [[]] },
  ...Object.fromEntries(Object.entries(scenarios).map(([name, list]) => [name, { call: playOn(parts), inputs: list.map((scenario) => [scenario]) }])),
};
