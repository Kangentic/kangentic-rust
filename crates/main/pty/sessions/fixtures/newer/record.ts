// What the desktop app at d1b1d8652 does, which is newer than 0.74.0. Record it with `--original <clone>`.
import '../../../../activity-engine/tracking/fixtures/record/no-builtin-modules';
import { longerWait, startsThatGitEnded } from '../recordings/launches';
import { inputReady, letGoOnHost, managerStory, pausedWithoutId, shellsHeld, slowShells, type Step, type Story } from '../recordings/manager';
import { AT_HOST, stream } from '../recordings/manager-stories';
import { shellLineStates } from '../recordings/outputs';
import { startSlow } from '../recordings/rows';

const ONE = 'session-1';
const QUOTED = '019d60ac-b67c-7a22-bcbb-af55c8295c38';
const OTHER = '11111111-2222-4333-8444-555555555555';
const OWN = '4231e6aa-5409-4749-9272-270e9aab079b';

/** An agent that prints its id, and one whose output nobody reads for it. */
const prints = { activity: 'hooks', reportsStart: true, givesId: 'output', idPattern: '[0-9a-f-]{36}' } as const;
const hooked = { ...prints, givesId: 'hook' } as const;

const says = (id: string) => `session id: ${id}`;
const spawn = (extra: Record<string, unknown> = {}): Step => ['spawn', { id: ONE, agentName: 'codex', openingPrompt: 'command_line', ...extra }];
const call = (name: string, ...values: unknown[]): Step => ['call', name, ...values];
const reported = (capturedId: string): Step => ['host', { type: 'agentSessionId', sessionId: ONE, capturedId }];
const wait = (milliseconds: number): Step => ['wait', milliseconds];
const look: Step = ['look', [ONE], ['00000001-0000-0000-0000-000000000000']];
const running: Step = ['host', { type: 'outputSeen', sessionId: ONE, chunks: 1 }, { type: 'agentOutput', sessionId: ONE }, stream(ONE, [{ type: 'session_start' }])];
const quoting = `codex 'The last run said ${says(QUOTED)} before it died.'`;
const printed = (...lines: string[]) => ({ getRawScrollback: [{ value: `$ ${quoting}\r\n${lines.join('\r\n')}\r\n` }] });
const pause = [call('suspend', ONE, {}), wait(5_000), look];
const REJOINED = { remote: [{ value: [{ sessionId: ONE, rejoined: true }] }] };

const stories: Story[] = [
  // An older host program reads the echoed command and tells its id. The agent's own comes after it.
  { agent: prints, steps: [spawn({ command: quoting }), running, reported(QUOTED), look, reported(`${QUOTED}'`), reported(OWN), look] },
  // A command that quotes nothing, and one that holds the id of the conversation it goes on with.
  { agent: prints, steps: [spawn({ command: 'codex hello' }), running, reported(QUOTED), look] },
  { agent: prints, steps: [spawn({ command: `codex resume ${OWN} 'and see ${QUOTED}'`, agentSessionId: OWN }), running, look] },
  // A message can name the agent's own id too, before the agent has told it.
  {
    agent: prints,
    steps: [spawn({ command: `codex resume ${OWN}`, agentSessionId: OWN }), running, call('write', ONE, `see ${OWN} and ${OTHER}`), reported(OTHER), look, reported(OWN), look],
  },
  // Messages: the ids go with the next write, once, until the agent's own id is known.
  {
    agent: prints,
    steps: [
      spawn({ command: quoting }), running, call('write', ONE, `see ${OTHER} and ${QUOTED}`), call('write', ONE, `once more ${OTHER}`), call('write', ONE, '/go on\r'), reported(OTHER), look,
      reported(OWN), call('write', ONE, 'see 33333333-2222-4333-8444-555555555555'), look,
    ],
  },
  // A text that goes out in pieces is told of as a whole first.
  {
    agent: prints,
    steps: [
      spawn({ command: 'codex' }), running, call('noteSentText', ONE, `see ${QUOTED}`), call('noteSentText', ONE, `and ${OTHER}, ${QUOTED}`), call('writeRaw', ONE, ''), call('writeRaw', ONE, `see ${QUOTED.slice(0, 9)}`),
      call('writeRaw', ONE, QUOTED.slice(9)), call('noteSentText', ONE, `see ${OWN}`), call('write', ONE, '', 'system'), call('write', ONE, 'x', 'user'), call('noteSentText', 'nobody', `see ${QUOTED}`), reported(QUOTED), look,
    ],
  },
  // What a person types names a conversation they go to.
  { agent: prints, steps: [spawn({ command: 'codex' }), running, call('write', ONE, `/resume ${QUOTED}\r`, 'user'), reported(QUOTED), look] },
  // Nobody reads this agent's output for an id, and a plain shell has no agent.
  { agent: hooked, steps: [spawn({ command: 'codex' }), running, call('write', ONE, `see ${QUOTED}`), look] },
  { agent: prints, steps: [spawn({ command: quoting, bare: true }), call('write', ONE, `see ${OTHER}`), look] },
  // The look at a pause asks for what this run printed alone, and passes over what was sent.
  { agent: prints, answers: printed(says(OWN)), steps: [spawn({ command: quoting }), running, ...pause] },
  { agent: prints, answers: printed('Done.'), steps: [spawn({ command: quoting }), running, ...pause] },
  { agent: prints, answers: printed(says(OTHER), says(OWN)), steps: [spawn({ command: quoting }), running, call('write', ONE, `see ${OTHER}`), ...pause] },
  { agent: prints, answers: printed(says(OTHER)), steps: [spawn({ command: quoting, agentSessionId: OWN }), running, ...pause] },
  // A session that a host kept: the text it was opened with was typed by the app that started it.
  ...[{ openingText: `codex\nsee ${QUOTED}` }, {}].map((opening): Story => ({
    agent: prints, answers: REJOINED,
    steps: [['relay', {}], ['adopt', { id: ONE, agentName: 'codex', ...AT_HOST, command: '', ...opening }], wait(300), call('write', ONE, `see ${OTHER}`), reported(QUOTED), look],
  })),
];

const files = { '/project/file': '', '/bin/bash': '', '/home/dev/file': '' };

export default {
  ...pausedWithoutId,
  ...letGoOnHost,
  ...slowShells,
  ...shellsHeld,
  ...inputReady,
  ...longerWait,
  ...startsThatGitEnded,
  ...shellLineStates,
  ...startSlow,
  'manager-sent-ids': {
    call: managerStory, platform: 'linux' as const, files: (_story: Story, disk: Record<string, string>) => disk,
    inputs: stories.map((story): [Story, Record<string, string>] => [story, files]),
  },
};
