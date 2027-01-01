import './record/window';
import { playOn, startOf, type Part, type Scenario } from './record/stage';
import { artifactScenarios, artifactStores } from './record/artifacts';
import { graphScenarios, graphStores } from './record/graph';
import { pageScenarios, pageStores } from './record/pages';
import { projectScenarios, projectStores } from './record/projects';
import { sessionScenarios, sessionStores } from './record/sessions';
import { settingsScenarios, settingsStores } from './record/settings';
import { workflowScenarios, workflowStores } from './record/workflows';
import { smallScenarios, smallStores } from './record/small-stores';
// Its inputs come from a row of random numbers that other recordings there share.
import { nextProjectEntry } from '../../../utils/text/fixtures/record/screen-text';

const parts: Record<string, Part> = { ...smallStores, ...settingsStores, ...projectStores, ...workflowStores, ...pageStores, ...artifactStores, ...graphStores, ...sessionStores };
const scenarios: Record<string, Scenario[]> = { ...smallScenarios, ...settingsScenarios, ...projectScenarios, ...workflowScenarios, ...pageScenarios, ...artifactScenarios, ...graphScenarios, ...sessionScenarios };

export default {
  'start-state': { call: startOf(parts), inputs: [[]] },
  ...Object.fromEntries(Object.entries(scenarios).map(([name, list]) => [name, { call: playOn(parts), inputs: list.map((scenario) => [scenario]) }])),
  ...nextProjectEntry,
};
