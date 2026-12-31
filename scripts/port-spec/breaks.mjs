/**
 * Ways to break the port, for the proof of `same-tests.mjs`. The app still starts with each, so that a case fails at what it looks at. This
 * file goes with that one.
 *
 * `page` is a script that each page of the port runs between the one with its window and the one with `window.electronAPI`. So it is in the
 * way of both, of what the page asks and of what a test asks. `environment` is what the program finds.
 */
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

/** Runs `body` once in a page that has a window. `core` is what it asks the core through. */
const inPage = (body) => `{
  const core = window.__TAURI__?.core;
  if (core && !window.electronAPI) {
    const invoke = core.invoke;
    /** Whoever listens on this channel hears nothing. */
    const silence = (channel) => Object.defineProperty(channel, 'onmessage', { get: () => null, set: () => undefined });
    /** Whoever listens on this one hears the first message and no other. */
    const hearOnce = (channel) => {
      let hear = channel.onmessage;
      Object.defineProperty(channel, 'onmessage', {
        get: () => { const first = hear; hear = null; return first; },
        set: () => undefined,
      });
    };
    ${body}
  }
}`;

/** Answers these messages as the core does, and never asks it. */
const unasked = (names, answer) => `core.invoke = (command, members) => (
      command === 'core_request' && ${JSON.stringify(names)}.includes(members.name) ? Promise.resolve(${JSON.stringify(answer)}) : invoke(command, members)
    );`;

export const BREAKS = {
  // The first message is the state of the core, and the page starts with it.
  'no push arrives': {
    page: inPage(`core.invoke = (command, members) => {
      if (command === 'core_follow' && members.topic === 'app.push') hearOnce(members.updates);
      return invoke(command, members);
    };`),
  },
  // Its text comes while it prints, and as a whole when somebody asks. A canvas draws its letters in a font.
  'no terminal shows anything': {
    page: inPage(`${unasked(['session:getScrollback'], '""')}
    const answered = core.invoke;
    core.invoke = (command, members) => {
      if (command === 'terminal_join') silence(members.updates);
      return answered(command, members);
    };
    for (const kind of [CanvasRenderingContext2D, OffscreenCanvasRenderingContext2D]) {
      Object.defineProperty(kind.prototype, 'font', { get: () => '10px sans-serif', set: () => undefined });
    }`),
  },
  'typed text is lost': {
    page: inPage("core.invoke = (command, members) => (command === 'terminal_type' ? Promise.resolve(null) : invoke(command, members));"),
  },
  'a task stays where it is': { page: inPage(unasked(['task:move'], 'null')) },
  // For the cases about settings, files and projects. The language has a way of its own, by the arguments of the window. The Git in `broken/`
  // stands for an app that leaves something in the home folder.
  'what a user sets, attaches or deletes is forgotten': {
    page: inPage(`${unasked(['config:set', 'attachment:add', 'project:delete'], 'null')}
    const kept = core.invoke;
    core.invoke = async (command, members) => {
      const answer = await kept(command, members);
      const isSettings = command === 'core_request' && ['config:get', 'config:getGlobal'].includes(members.name) && typeof answer === 'string';
      return isSettings ? answer.replace(/"displayLanguage":"[^"]*"/, '"displayLanguage":"en"') : answer;
    };
    window.__kangenticWindowArguments = window.__kangenticWindowArguments?.filter((one) => !one.startsWith('--kangentic-locale='));`),
    environment: { PATH: [path.join(ROOT, 'scripts', 'port-spec', 'broken'), process.env.PATH].join(path.delimiter) },
  },
  // Node loads it before the mock agent, and nothing else is ended by it.
  'an agent ends at once': { environment: { NODE_OPTIONS: `--require=${path.join(ROOT, 'scripts', 'port-spec', 'end-agents.cjs')}` } },
};
