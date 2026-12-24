import './record/window';
import { playOn, startOf, type Part, type Scenario } from './record/stage';
import { projectScenarios, projectStores } from './record/projects';
import { settingsScenarios, settingsStores } from './record/settings';
import { workflowScenarios, workflowStores } from './record/workflows';
import { smallScenarios, smallStores } from './record/small-stores';

const parts: Record<string, Part> = { ...smallStores, ...settingsStores, ...projectStores, ...workflowStores };
const scenarios: Record<string, Scenario[]> = { ...smallScenarios, ...settingsScenarios, ...projectScenarios, ...workflowScenarios };

export default {
  'start-state': { call: startOf(parts), inputs: [[]] },
  ...Object.fromEntries(Object.entries(scenarios).map(([name, list]) => [name, { call: playOn(parts), inputs: list.map((scenario) => [scenario]) }])),
};
