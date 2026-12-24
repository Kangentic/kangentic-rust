import './record/window';
import { playOn, startOf, type Part, type Scenario } from './record/stage';
import { pageScenarios, pageStores } from './record/pages';
import { projectScenarios, projectStores } from './record/projects';
import { settingsScenarios, settingsStores } from './record/settings';
import { workflowScenarios, workflowStores } from './record/workflows';
import { smallScenarios, smallStores } from './record/small-stores';

const parts: Record<string, Part> = { ...smallStores, ...settingsStores, ...projectStores, ...workflowStores, ...pageStores };
const scenarios: Record<string, Scenario[]> = { ...smallScenarios, ...settingsScenarios, ...projectScenarios, ...workflowScenarios, ...pageScenarios };

export default {
  'start-state': { call: startOf(parts), inputs: [[]] },
  ...Object.fromEntries(Object.entries(scenarios).map(([name, list]) => [name, { call: playOn(parts), inputs: list.map((scenario) => [scenario]) }])),
};
