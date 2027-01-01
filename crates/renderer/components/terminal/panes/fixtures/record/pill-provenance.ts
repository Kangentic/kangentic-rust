/** Where the model and the effort on the bar under a terminal come from. */
import { resolveEffortDisplay, resolveModelDisplay } from '../../../../../../../src/renderer/utils/pill-provenance';

/** Every way to pick one value from each list. */
const everyWay = (...lists: readonly unknown[][]): unknown[][] =>
  lists.reduce<unknown[][]>((ways, list) => ways.flatMap((way) => list.map((value) => [...way, value])), [[]]);

const pills = [null, '', 'low', 'high'];
const optional = [null, '', 'x'];

export default {
  'pill-effort': {
    call: (live: string | null, task: string | null, lane: string | null, project: string | null) => resolveEffortDisplay({
      liveEffort: live, taskEffortOverride: task, swimlaneEffortOverride: lane, projectDefaultEffort: project,
    }),
    inputs: everyWay(pills, pills, pills, [null, 'medium']),
  },
  'pill-model': {
    call: (live: string | null, task: string | null, lane: string | null, project: string | null, landed: boolean) => resolveModelDisplay({
      liveModelName: live, telemetryLanded: landed, taskModelOverride: task, swimlaneModelOverride: lane, projectDefaultModel: project,
    }),
    inputs: [...everyWay(optional, optional, optional, [null, ''], [false, true]), [null, null, null, 'opus', false], [null, 'a', 'b', null, false], [null, null, 'b', 'opus', false]],
  },
};
