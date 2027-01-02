// What the desktop app at d1b1d8652 does, which is newer than 0.74.0. Record it with `--original <clone>`.
import '../../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../../agent/launch/fixtures/record/loading-starts';
import { end, FLAG, init, prompt, shell, shellEnd, start, stop, tell, wait } from '../record/activity-engine';
import '../../../../agent/launch/fixtures/record/loading-ends';

const command = { detailIsCommand: true };

export default {
  'activity-engine': {
    call: tell,
    inputs: [
      // A command of one word looks like an id. Two of them run at once, and each counts once.
      [init, prompt, start('t1', { detail: 'make' }), shell('make', { toolId: 't1', ...command }), start('t2', { detail: 'make' }), shell('make', { toolId: 't2', ...command }),
        shell('bash_1'), shell('bash_2'), stop, shellEnd('bash_1'), shellEnd('bash_2'), wait(400)],
      [init, prompt, shell('make', command), stop, shellEnd('make'), wait(30_000), wait(400)],
      [init, prompt, shell('make', { detailIsCommand: false }), stop, shellEnd('make'), wait(400)],
      [init, prompt, shell('npm run dev', command), shell(undefined, command), shell('', command), shell(FLAG, { toolId: 't3', ...command }), shell('bash_3', { toolId: 't3' }), end('t3')],
    ].map((steps) => [{}, steps]),
  },
};
