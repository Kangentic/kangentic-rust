/**
 * What `port-box-agents.mjs` can measure in the test container: the script of each probe, which switches it takes and
 * how it is called. `agents-inside.mjs` builds the port and runs them.
 */
import path from 'node:path';

const asSwitches = (given) => Object.entries(given).flatMap(([name, value]) => (value === true ? [`--${name}`] : [`--${name}`, value]));

export const PROBES = {
  agents: {
    script: path.join('scripts', 'port-actions', 'agents.mjs'),
    takes: ['only', 'program', 'against'],
    argumentsFor: (executable, runs, folder, given) => [executable, runs, folder, ...asSwitches(given)],
  },
  launch: {
    script: path.join('scripts', 'port-actions', 'launch.mjs'),
    takes: ['only', 'program', 'hold', 'against', 'slow-origin', 'profile'],
    argumentsFor: (executable, runs, folder, given) => [executable, runs, folder, ...asSwitches(given)],
  },
  ladder: {
    script: path.join('scripts', 'port-bench', 'ladder.mjs'),
    takes: ['program', 'against', 'profile', 'steps'],
    // There a `--program` names a whole program.
    argumentsFor: (executable, runs, folder, { program, ...given }) => (
      ['--build', executable, '--rounds', runs, '--out', folder, ...(program ? ['--only', program] : []), ...asSwitches(given)]
    ),
  },
  soak: {
    script: path.join('scripts', 'port-actions', 'soak.mjs'),
    takes: ['program', 'minutes'],
    argumentsFor: (executable, _runs, folder, given) => [executable, folder, ...asSwitches(given)],
  },
};

/** The switches a person can give, as `parseArgs` wants them. */
export const PROBE_SWITCHES = {
  only: { type: 'string' },
  program: { type: 'string' },
  hold: { type: 'string' },
  against: { type: 'string' },
  'slow-origin': { type: 'string' },
  profile: { type: 'boolean' },
  steps: { type: 'string' },
  minutes: { type: 'string' },
};

const givenOf = (options) => Object.entries(options).filter(([name, value]) => name in PROBE_SWITCHES && value !== undefined);

/** The switches as words, or an error that says what is wrong with them. */
export function checkSwitches(probes, options) {
  const unknown = probes.find((probe) => !Object.hasOwn(PROBES, probe));
  if (unknown !== undefined) throw new Error(`There is no probe ${unknown}: ${Object.keys(PROBES).join(', ')}, or some of them with commas`);
  const given = givenOf(options);
  for (const [name, value] of given) {
    if (!probes.some((probe) => PROBES[probe].takes.includes(name))) throw new Error(`--${name} is for ${Object.keys(PROBES).filter((probe) => PROBES[probe].takes.includes(name)).join(' and ')}`);
    if (value !== true && !/^[\w,-]+$/.test(value)) throw new Error(`--${name} takes letters, digits and commas`);
  }
  if (options.only !== undefined && probes.length > 1) throw new Error('--only names the parts of one probe, so ask for one');
  return asSwitches(Object.fromEntries(given));
}

/** What a probe is called with. It gets only the switches it takes. */
export function callOf(probe, { executable, runs, folder, options }) {
  const { script, takes, argumentsFor } = PROBES[probe];
  const given = Object.fromEntries(givenOf(options).filter(([name]) => takes.includes(name)));
  return [script, ...argumentsFor(executable, runs, folder, given)];
}
