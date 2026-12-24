import './record/window';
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
};
