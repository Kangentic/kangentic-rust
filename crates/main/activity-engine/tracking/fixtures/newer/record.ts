// What the desktop app at d1b1d8652 does, which is newer than 0.74.0. Record it with `--original <clone>`.
import '../record/no-builtin-modules';
import { OpenWorkLedger } from '../../../../../../src/main/activity-engine/open-work-ledger';
import { Dice, drive, event, rolled, type Step } from '../record/helpers';
import { cycles, row, STORIES as WATCHER_STORIES, TERMINAL, watch, watched } from '../record/shells';
import { HOLD, LOOK, NEWER_SCENES, PARSER, PROCESSES, run, STORIES } from '../record/telemetry';

// A session on a host: its terminal has no process here, which `roots` says with `null`.
const held = (...named: string[]): Step => ['set', 'shells', { far: { named, unnamed: 0 } }];
const far = (...named: string[]): Step[] => [['set', 'roots', { far: null }], held(...named), ['registerSession', 'far']];

const HOST_STORIES: Step[][] = [
  // Its ended shells come from the transcript, also while no list of processes can be read.
  [...far('b1', 'b2'), ['set', 'fails', true], ['advance', 2000], ['set', 'terminated', ['b1']], ['advance', 2000], ['set', 'ledger', ['kept']], ['set', 'terminated', ['b2', 'kept']], ...cycles(2)],
  // An id that is the number of a process here names none of it, and neither does a number that is told.
  [...far('11', 'b2'), ['set', 'processes', TERMINAL], ['set', 'tools', { far: 1 }], ['noteBackgroundShellStarted', 'far', '11', true], ['registerShellPid', 'far', 'b2', 11], ...cycles(1), ['set', 'processes', []], ...cycles(3)],
  // Nobody looks for its agent here.
  [...far(), ['set', 'candidates', ['far']], ['requestAgentAbsenceCheck', 'far'], ...cycles(2), ['advance', 70_000], ['cancelAgentAbsenceCheck', 'far'], ...cycles(1)],
  // Its terminal is gone, which ends the look and tells of no death.
  [...far('b1'), ...cycles(1), ['set', 'roots', {}], ...cycles(2), ['set', 'roots', { far: null }], ...cycles(1), ['registerSession', 'far'], ...cycles(1), ['unregisterSession', 'far'], ...cycles(1)],
  // One without a terminal is not watched.
  [['set', 'roots', {}], held('b1'), ['registerSession', 'far'], ...cycles(2)],
  // Beside a session here, whose list is on its way, and once that one is gone the looks come at the usual pace.
  [
    ...watched([...TERMINAL, row(12, 11, 'cmd')]), ['set', 'roots', { one: 10, far: null }], held('b1'), ['registerSession', 'far'], ...cycles(6), ['set', 'held', true], ...cycles(2), ['set', 'held', false], ['release'],
    ...cycles(2), ['unregisterSession', 'one'], ...cycles(3),
  ],
  // The next terminal of a session is at the other place.
  [...far('b1'), ...cycles(1), ['set', 'roots', { far: 10 }], ['set', 'processes', TERMINAL], ['registerSession', 'far'], ...cycles(1), ['set', 'roots', { far: null }], ['registerSession', 'far'], ['set', 'processes', []], ...cycles(2)],
  [...far('b1'), ['dispose'], ...cycles(1)],
  // A session here comes back on a host while the list of processes is on its way.
  [
    ...watched([...TERMINAL, row(12, 11, 'cmd')]), ...cycles(1), ['set', 'held', true], ...cycles(1), ['set', 'roots', { one: null }], ['registerSession', 'one'], ['set', 'processes', []], ['set', 'held', false], ['release'],
    ...cycles(3),
  ],
];

/** Two sessions on a host and one here, with what can happen to them in any order. */
const hostStory = (dice: Dice): Step[] => {
  const roots: Record<string, number | null> = { one: 10, far: null, away: null };
  const shells: Record<string, { named: string[]; unnamed: number }> = { far: { named: [], unnamed: 0 }, away: { named: [], unnamed: 0 } };
  let nextShell = 1;
  const steps: Step[] = [
    ['set', 'roots', { ...roots }], ['set', 'alive', [10]], ['set', 'processes', [...TERMINAL, ...(dice.chance(0.5) ? [row(12, 11, 'cmd')] : [])]], ['set', 'shells', structuredClone(shells)],
    ...(dice.chance(0.7) ? [['registerSession', 'one'] as Step] : []), ['registerSession', 'far'], ['registerSession', 'away'],
  ];
  for (let step = 0; step < 60; step += 1) {
    const sessionId = dice.pick(['far', 'far', 'away']);
    const { named } = shells[sessionId];
    const roll = dice.below(100);
    if (roll < 40) steps.push(['advance', dice.pick([500, 2000, 2000, 4000, 6000, 30_000])]);
    else if (roll < 55) {
      const shellId = dice.pick([`shell-${nextShell++}`, '11', '12']);
      if (!named.includes(shellId)) named.push(shellId);
      steps.push(['set', 'shells', structuredClone(shells)], ['noteBackgroundShellStarted', sessionId, shellId, dice.chance(0.3)]);
    } else if (roll < 65) {
      const ended = named.splice(dice.below(named.length + 1), 1);
      steps.push(['set', 'terminated', ended]);
      if (dice.chance(0.5)) steps.push(['set', 'shells', structuredClone(shells)]);
    } else if (roll < 70) steps.push(['set', 'ledger', dice.pick([[], ['kept-1'], ['kept-1', 'kept-2']])]);
    else if (roll < 75) steps.push(['set', 'terminated', dice.pick([[], ['kept-1']])]);
    else if (roll < 79) steps.push(['set', 'fails', dice.chance(0.5)]);
    else if (roll < 83) steps.push(['set', 'candidates', dice.pick([[], ['far'], ['far', 'away']])]);
    else if (roll < 87) steps.push([dice.pick(['requestAgentAbsenceCheck', 'cancelAgentAbsenceCheck']), sessionId]);
    else if (roll < 90) steps.push(['registerShellPid', sessionId, 'shell-1', dice.pick([11, 12, 99])]);
    else if (roll < 94) {
      if (sessionId in roots) delete roots[sessionId];
      else roots[sessionId] = null;
      steps.push(['set', 'roots', { ...roots }]);
    } else if (roll < 97) steps.push(['unregisterSession', dice.pick(['one', sessionId])]);
    else steps.push(['registerSession', dice.pick(['one', sessionId])]);
  }
  return [...steps, ['advance', 10_000]];
};

const named = (detail: string, fields: object = {}, ts = 0) => event('background_shell_start', { detail, ...fields }, ts);
const ledger: Step[][] = [
  // A command of one word is no id, and its shell still gets it.
  [
    ['observe', 'one', named('make', { detailIsCommand: true })], ['noteHoldingShell', 'one', 'bash_1', 1000], ['get', 'one'],
    ['observe', 'one', named('make')], ['noteHoldingShell', 'one', 'bash_2', 1000], ['get', 'one'],
    ['observe', 'one', event('tool_start', { tool: 'Bash', toolId: 't1', detail: 'ls' })], ['observe', 'one', named('make', { detailIsCommand: true, toolId: 't1' })], ['noteHoldingShell', 'one', 'make', 1000], ['get', 'one'],
    ['observe', 'one', event('background_shell_start', { detailIsCommand: true })], ['observe', 'one', named('', { detailIsCommand: true })], ['noteHoldingShell', 'one', 'bash_3', 1000], ['get', 'one'],
  ],
  // Only a limit that ran out moves, and only for that session.
  [
    ['deferExpiry', 'one', 500],
    ...['one', 'two'].flatMap((sessionId): Step[] => [['noteHoldingShell', sessionId, 'early', 1000, 1000], ['noteHoldingShell', sessionId, 'late', 1000, 9000], ['noteHoldingShell', sessionId, 'none', 1000]]),
    ...[1999, 2000, 2001, 9999, 20_000].flatMap((now): Step[] => [['deferExpiry', 'one', now], ['get', 'one'], ['get', 'two'], ['expiredShellIds', 'one', now]]),
  ],
];

const start = (shellId: string, fields: object = {}, ts = 1000): Step => ['ingestEvents', 'one', [event('prompt', {}, ts), named(shellId, fields, ts), event('idle', {}, ts)], null];
const LOCAL: Step[] = [['set', 'roots', { one: 100 }], ['set', 'processes', PROCESSES.slice(0, 2)]];
const HOST: Step[] = [['set', 'roots', { one: null }], ['set', 'candidates', ['one']]];
const scenes: Step[][] = [
  // The clock of the host is behind and ahead: a limit counts from when its start was read here.
  ...[-240_000, 240_000].flatMap((by) => [LOCAL, HOST].map((place): Step[] => [
    ['advance', 1_000_000], ...place, ['initSession', 'one', PARSER, true], start('monitor-1', { expiresAfterMs: 120_000 }, 1_000_000 + by), LOOK, ['advance', 119_000], LOOK, ['advance', 60_000], LOOK, ['advance', 10_000], LOOK,
  ])),
  // The link is down while the limit runs out, and the shell gets its whole grace afterwards.
  [
    ['advance', 1000], ...HOST, ['initSession', 'one', PARSER, true], start('monitor-1', { expiresAfterMs: 30_000 }), start(HOLD, { expiresAfterMs: 900_000 }), ['advance', 10_000], ['set', 'held', ['one']],
    ['advance', 600_000], LOOK, ['set', 'held', []], ['noteLinkRestored', ['one']], LOOK, ['advance', 50_000], LOOK, ['advance', 20_000], LOOK,
  ],
  // The five minutes of a shell that nobody can see begin again with the link.
  [
    ['advance', 1000], ...HOST, ['initSession', 'one', PARSER, true], start('shell-1'), ['advance', 200_000], ['set', 'held', ['one']], ['advance', 400_000], LOOK, ['set', 'held', []], ['noteLinkRestored', ['one', 'nobody']],
    ['advance', 290_000], LOOK, ['advance', 20_000], LOOK,
  ],
  // On a host only the transcript tells of an end.
  [
    ['advance', 1000], ...HOST, ['initSession', 'one', PARSER, true], start('shell-1'), ['requestAgentAbsenceCheck', 'one'], ['advance', 10_000], LOOK, ['set', 'terminated', ['shell-1']], ['advance', 2000], LOOK, ['set', 'roots', {}], ['advance', 10_000], LOOK,
  ],
  // The hook of a command is read after its shell was seen twice, and a short shell ends beside it. Only an agent that
  // reports the ends of its shells keeps the hold. A tool call, a command without an id and one with an id tell of it.
  ...[['one'], []].flatMap((reportsEnds) => [
    [event('tool_start', { tool: 'Bash', detail: 'make', toolId: 'tool-1' }, 1_008_000), named('shell-1', { toolId: 'tool-1' }, 1_008_000)], [named('npm run watch', {}, 1_008_000), named('shell-1', {}, 1_008_000)], [named('shell-1', {}, 1_008_000)],
  ].map((events): Step[] => [
    ['advance', 1_000_000], ['set', 'reportsEnds', reportsEnds], ...LOCAL, ['initSession', 'one', PARSER, true], ['ingestEvents', 'one', [event('prompt', {}, 1_000_000)], null], ['advance', 2000], ['set', 'processes', PROCESSES.slice(0, 3)],
    ['advance', 4000], ['set', 'processes', PROCESSES.slice(0, 4)], ['advance', 2000], ['ingestEvents', 'one', [...events, event('idle', {}, 1_008_000)], null], ['advance', 4000], LOOK, ['set', 'processes', PROCESSES.slice(0, 3)],
    ['advance', 10_000], LOOK, ['set', 'terminated', ['shell-1']], ['advance', 4000], LOOK,
  ])),
  // The five minutes let a shell go that the list of open work still has. A mark as a service closes it there, and no other.
  [
    ['advance', 1000], ...HOST, ['initSession', 'one', PARSER, true], start('shell-1'), start('shell-2'), ['advance', 400_000], LOOK, ['markBackgroundShellsAsServices', 'one', ['shell-1', 'never-seen']], LOOK, ['markBackgroundShellsAsServices', 'nobody', ['shell-2']], LOOK,
  ],
  // Where the agent says the output goes is kept for a shell with an id, until the session is cleared or gone.
  ...['clearSessionTracking', 'removeSession'].map((ends): Step[] => {
    const told = (id: string, shellOutputPath?: string, ts = 1000) => ['ingestEvents', 'one', [named(id, { shellOutputPath }, ts)], null] as Step;
    const ask = (id: string, sessionId = 'one') => ['getReportedShellOutputPath', sessionId, id] as Step;
    return [
      ['advance', 1000], ...HOST, ['initSession', 'one', PARSER, true], told('shell-1', '/tmp/tasks/shell-1.output'), told('shell-2'), told('npm run dev', '/tmp/tasks/none.output'), told('shell-3', ''),
      ['ingestEvents', 'one', [event('tool_end', { tool: 'Bash', detail: 'shell-4', shellOutputPath: '/tmp/tasks/shell-4.output' }, 1000)], null], ask('shell-1'), ask('shell-2'), ask('npm run dev'), ask('shell-3'), ask('shell-4'), ask('shell-1', 'two'),
      told('shell-1'), ask('shell-1'), told('shell-1', '/tmp/tasks/other.output'), ask('shell-1'), ['ingestEvents', 'one', [event('background_shell_end', { detail: 'shell-1' }, 1000)], null], ask('shell-1'), [ends, 'one'], ask('shell-1'),
    ];
  }),
  // A command of one word is no shell to look for, and the id that follows is.
  [
    ['advance', 1000], ...LOCAL, ['initSession', 'one', PARSER, true], ['advance', 2000],
    ['ingestEvents', 'one', [event('prompt', {}, 3000), event('tool_start', { tool: 'Bash', detail: 'make', toolId: 'tool-1' }, 3000), named('make', { toolId: 'tool-1', detailIsCommand: true }, 3000)], null], LOOK,
    ['ingestEvents', 'one', [named('shell-1', { toolId: 'tool-1' }, 3100), event('idle', {}, 3200)], null], LOOK, ['ingestEvents', 'one', [event('background_shell_end', { detail: 'shell-1' }, 3300)], null], LOOK,
  ],
];

export default {
  'bg-shell-watcher': { call: watch, inputs: [...WATCHER_STORIES, ...rolled(40, hostStory), ...HOST_STORIES.map((steps): [Step[]] => [steps])] },
  'open-work': { call: (script: Step[]) => drive(new OpenWorkLedger(), script), inputs: ledger.map((steps): [Step[]] => [steps]) },
  'session-telemetry': { call: run, inputs: [...[...NEWER_SCENES, ...scenes].map((steps): [boolean, Step[]] => [true, steps]), ...STORIES] },
};
