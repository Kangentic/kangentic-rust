import './record/window';
import {
  automationCounts, boardActions, boardScenarios, settledPins, sharedSwimlanes, sharedTasks,
} from './record/board';
import { BASES, play, startState, type Scenario } from './record/scenario';
import { sessionActions, sessionLists, sessionReadings, sessionScenarios } from './record/sessions';

export default {
  bases: { call: (rows: unknown) => rows, inputs: [[BASES]] },
  'start-state': { call: startState, inputs: [[]] },
  'session-scenarios': {
    call: (scenario: Scenario) => play(sessionActions, scenario),
    inputs: sessionScenarios.map((scenario) => [scenario]),
  },
  'session-readings': sessionReadings,
  'session-lists': sessionLists,
  'board-scenarios': {
    call: (scenario: Scenario) => play(boardActions, scenario),
    inputs: boardScenarios.map((scenario) => [scenario]),
  },
  'shared-tasks': sharedTasks,
  'shared-swimlanes': sharedSwimlanes,
  'settled-pins': settledPins,
  'automation-counts': automationCounts,
};
