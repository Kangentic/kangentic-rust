/**
 * Proves that a file of screen tests in Rust can take the place of the one in TypeScript. Only then the old one goes. This script
 * goes with the last of them.
 *
 *   node scripts/port-spec/same-tests.mjs --move <run>      moves the files that a run on GitHub has proven. It plays nothing
 *   node scripts/port-spec/same-tests.mjs <names>           plays the proof here, to look at a few files. Each names an old file and its new one
 *
 *   --workers <n>   at most 3, which is also the usual number
 *   --only <break>  plays only this broken page, to look at one that differs
 *   --write <file>  for a part of the run on GitHub: writes what it found there, and ends with 0 also when files differ
 *   --join <folder> for the end of that run: makes one list of what the parts wrote, and ends with 0 only when each file is proven
 *
 * `/run-on-github` starts the proof there, with `proof` as what to run. Both files have the same cases, and all pass on the port and on
 * the original: three times in Rust, and once in TypeScript. A file for what the original does not have plays on the port alone. Each case looks at as many things of each kind in both. Then the port's page is
 * broken in several ways, and each time both fail the same cases. A case that no break makes fail is named, because nothing shows yet that
 * the new one looks at anything. All that differs keeps the old file, until `EXPLAINED` says why it is fine.
 *
 * `--move` deletes each proven old file and names the new one in every list that had it. It leaves a file whose old or new text is not
 * the one that was proven. `PORT_SPEC_PAGE` and `PORT_SPEC_ORIGINAL_PAGE` name pages that are built already.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { didNodeEnd, isEndedByNode, pageFor, panicOf, play, SCREEN_DATE, VIEWER_SPEC } from '../port-spec.mjs';
import { allSpecs, fileOf, isRustOnly, leftOutEntry, readGroups, readLeftOut } from './files.mjs';
import { fetchProof, joined, LIST, listLines, pairOf, runProblem, versionsOf, whyItStays } from './proof.mjs';
import { listCases, takeTurn } from './results.mjs';
import { isRust, playRust, rustProgram } from './rust-screens.mjs';
import { startServer } from './serve.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

/** How often the new file plays on each app. The old one has played there each night, so it plays once. */
const ROUNDS = 3;

const swallow = (kinds, isTaken) => `for (const kind of ${JSON.stringify(kinds)}) window.addEventListener(kind, (event) => {
  if ((${isTaken})(event)) { event.stopImmediatePropagation(); event.preventDefault(); }
}, true);`;

/** Lets nobody set an attribute. To take it away afterwards would make the page slow, and a case then fails by chance. */
const withoutAttributes = (names, isTaken) => `{
  const setAttribute = Element.prototype.setAttribute;
  const isTaken = ${isTaken};
  Element.prototype.setAttribute = function (name, value) {
    if (!${JSON.stringify(names)}.includes(name) || !isTaken(String(value))) setAttribute.call(this, name, value);
  };
}`;

const isOdd = '(value) => [...value].reduce((sum, letter) => sum + letter.charCodeAt(0), 0) % 2 === 1';

/** Ways to break a page. The app still starts on each, so that a case fails at what it looks at. */
export const BREAKS = {
  'no key arrives': swallow(['keydown', 'keyup'], '() => true'),
  'no click arrives': swallow(['click', 'dblclick', 'contextmenu'], '() => true'),
  'no pointer arrives': swallow(['pointerdown', 'pointermove', 'mousedown', 'mousemove', 'wheel'], '() => true'),
  'nobody can stop an event': `for (const name of ['stopPropagation', 'stopImmediatePropagation', 'preventDefault']) Event.prototype[name] = () => {};`,
  'half of the test ids are gone': withoutAttributes(['data-testid'], isOdd),
  'no labels and states': withoutAttributes(['aria-label', 'aria-checked', 'aria-selected', 'aria-expanded', 'aria-pressed'], '() => true'),
  'all is transparent and small': `document.addEventListener('DOMContentLoaded', () => {
  const style = document.createElement('style');
  style.textContent = '* { max-width: 300px !important; background: none !important; color: red !important; text-box: normal !important; }';
  document.head.append(style);
});`,
};

/** What tells two lists of names apart. */
export function differentNames(old, now) {
  return [
    ...old.filter((name) => !now.includes(name)).map((name) => `only the old file has: ${name}`),
    ...now.filter((name) => !old.includes(name)).map((name) => `only the new file has: ${name}`),
  ];
}

/**
 * The cases that failed, by name. One that ran out of time is `timedOut` to Playwright, and one behind a `beforeAll` that failed is
 * `not-run`, where each in Rust makes that part anew.
 */
const failedOf = (cases) => new Set(cases.filter(({ status }) => status !== 'passed' && status !== 'skipped').map(({ name }) => name));

/** What differs between what the two files say about one broken page, and what both noticed. */
export function compareBroken(old, now) {
  const [oldFailed, newFailed] = [failedOf(old), failedOf(now)];
  return {
    differences: [
      ...[...oldFailed].filter((name) => !newFailed.has(name)).map((name) => `only the old one fails: ${name}`),
      ...[...newFailed].filter((name) => !oldFailed.has(name)).map((name) => `only the new one fails: ${name}`),
    ],
    noticed: [...oldFailed].filter((name) => newFailed.has(name)),
  };
}

/** What stands in place of a broken page for a case that none of them makes fail. */
export const NO_BREAK = 'no break';
/** And for one that does not look at the same number of things as before. */
export const COUNTS = 'assertions';

/**
 * Where a case looks at more or less than the old one did, by the kind of what it looks at. A case that failed is told as that, because
 * it did not come to its end.
 */
export function countProblems(old, now) {
  return (old ?? []).flatMap((before) => {
    const after = now?.find((one) => one.name === before.name);
    if (before.status !== 'passed' || after?.status !== 'passed') return [];
    if (!before.counted || !after.counted) return [`nobody counted what this case looks at: ${before.name}`];
    return [...new Set([...Object.keys(before.counted), ...Object.keys(after.counted)])].sort()
      .filter((kind) => before.counted[kind] !== after.counted[kind])
      .map((kind) => `${kind}: ${before.counted[kind] ?? 0} in the old file and ${after.counted[kind] ?? 0} in the new one: ${before.name}`);
  });
}

/** Cases that say what does not happen, so none of the breaks makes them fail. Each was tried on a page that is broken where it looks. */
const NOT_BROKEN = {
  'ui/pr_link_badge.rs': [
    {
      why: 'On a page whose tip names another place to sign in, both files fail in it',
      cases: [
        'PR pill on a host with no sign-in > the tip names where to connect, and a saved sign-in removes the line and re-reads the PR',
      ],
    },
  ],
  'ui/move_to_done_completion_store.rs': [
    {
      why: 'On a page where no flight into Done lands, both files fail in it',
      cases: [
        'FlyingCard - timer and immediate-finalize paths > finalizeCompletion fires immediately when [data-done-drop-zone] is absent',
        'FlyingCard - timer and immediate-finalize paths > stale fallback timer does not trigger an extra tasks.move after completingTask is replaced',
      ],
    },
  ],
  'ui/move_to_done_confirm.rs': [
    {
      why: 'On a page whose question has other words, both files fail in it',
      cases: [
        'Move to Done - Delete Worktree Confirmation > requestDoneConfirmDirect with pending changes shows danger dialog',
      ],
    },
  ],
  'ui/restore_from_done_shows_progress.rs': [
    {
      why: 'On a page that says Paused in place of what goes on, both files fail in it',
      cases: [
        'Restore from Done reports progress on both surfaces > the card shows the spawn label instead of Paused',
        'Restore from Done reports progress on both surfaces > the detail shows the launch overlay, not the dead terminal and not a Resume button',
      ],
    },
  ],
  'ui/monitor_writes_reach_board.rs': [
    {
      why: 'On a page that does not hear of a change in another window, both files fail in it',
      cases: [
        'the main window hears about a write from the detached monitor > task:changedInOtherWindow for the open project reloads the board',
      ],
    },
  ],
  'ui/task_activity_indicators.rs': [
    {
      why: 'On a page where a card without an agent has a bar, both files fail in it',
      cases: [
        'Task Activity Indicators > exited idle without usage > exited session does not show initializing bar',
        'Task Activity Indicators > exited idle without usage > stale exited session with null session_id does not show initializing bar',
      ],
    },
    {
      why: 'On a page whose bar for a paused or waiting agent does not show, both files fail in it',
      cases: [
        'Task Activity Indicators > suspended idle without usage > suspended task shows neither activity icon, and a "Paused" bottom bar with pause icon',
        'Task Activity Indicators > queued idle without usage > queued task shows "Queued..." bottom bar with a still clock',
      ],
    },
  ],
  'ui/notification_events.rs': [
    {
      why: 'On a page that does not hear which sound to play, both files fail in it',
      cases: [
        'A desktop notice leaves its sound to this window > main\'s play-sound push starts that event\'s chosen sound, and a desktop notice carries its event key',
      ],
    },
  ],
  'ui/session_fork_toast.rs': [
    {
      why: 'On a page that shows the toast at each change of a session, both files fail in it',
      cases: [
        'First id capture stays quiet (null -> id) > does not toast when a session captures its first agent id',
        'Fork on a background (non-current) project stays quiet (project gate) > does not toast when the forked session belongs to a non-current project',
        'Transient session (Command Terminal) fork stays quiet (transient gate) > does not toast when a transient (Command Terminal) session forks',
        'Fork on a non-running session stays quiet (status gate) > does not toast when the id-flip push also reports a non-running status',
      ],
    },
  ],
  'ui/spawn_stall_toast.rs': [
    {
      why: 'On a page whose bar has another word for what goes on, both files fail in it',
      cases: [
        'spawn stall: waiting label + notification > renders the distinct git-queue waiting label on the card',
      ],
    },
  ],
  'ui/remember_active_task.rs': [
    {
      why: 'On a page where no tab is the one that shows, both files fail in it',
      cases: [
        'Remember Active Task Tab > when remembered task has no running session the fallback auto-select takes over',
      ],
    },
  ],
  'ui/project_session_scope.rs': [
    {
      why: 'On a page where an agent works in each project, both files fail in it',
      cases: [
        'Project Session Scope > sidebar shows green spinning loader for project with thinking sessions',
        'Project Session Scope > sidebar shows no activity indicator for project with no running sessions',
        'Project Session Scope > count digits render next to icon for each activity type',
        'Project Session Scope > permission-blocked sessions count as idle, not active, in the sidebar',
        'Project Session Scope > transient sessions are excluded from sidebar activity counts',
        'Project Session Scope > non-running sessions are excluded from sidebar activity counts',
      ],
    },
  ],
  'ui/sidebar_command_terminals.rs': [
    {
      why: 'On a page where each project has a terminal, both files fail in it',
      cases: [
        'Sidebar Command Terminal indicator > no indicator for a project with no Command Terminals',
        'Sidebar Command Terminal indicator > a background project\'s terminals are visible without switching to it',
      ],
    },
    {
      why: 'On a page that does not hear of a click on a notice, both files fail in it',
      cases: [
        'Notification click reopen (App.tsx sibling of the sidebar indicator) > a notification click for a task on a different project defers the open instead of setting detail directly',
        'Notification click reopen (App.tsx sibling of the sidebar indicator) > a notification click with no task switches the project without opening any detail',
      ],
    },
  ],
  'ui/popout_loading_states.rs': [
    {
      why: 'On a page whose notice has other words, both files fail in it',
      cases: [
        'the Knowledge Graph window names the read, draws no pulsing bar, and lets the notice go',
      ],
    },
    {
      why: 'On a page that reads the figures of all projects too, both files fail in it',
      cases: [
        'the Usage window sends one first read, for the saved range and the current project',
      ],
    },
  ],
  'ui/popout_terminal_webgl_unavailable.rs': [
    {
      why: 'On a page that hears that the graphics card may draw, both files fail in it',
      cases: [
        'a pop-out page keeps terminals on the DOM renderer with no retry when the status says WebGL is off',
      ],
    },
  ],
  'ui/reduced_motion_animate_pulse.rs': [
    {
      why: 'On a page that pulses only for whoever wants no motion, both files fail in it',
      cases: [
        'prefers-reduced-motion: Tailwind stock .animate-pulse > animates normally without the OS preference',
        'prefers-reduced-motion: Tailwind stock .animate-pulse > stops animating under prefers-reduced-motion: reduce',
      ],
    },
  ],
  'ui/task_artifacts.rs': [
    {
      why: 'On a page whose chip has another size and is on compact cards too, both files fail in it',
      cases: [
        'Artifacts on a board card > a stacked artifacts pill whose first name is cut keeps its chevron whole and inside the pill (#1349)',
        'Artifacts on a board card > beside a PR pill at the Fill floor, the stacked artifacts pill keeps one line and the first name',
        'Artifacts on a board card > beside a PR pill, one artifact and the PR split the row in halves',
        'Artifacts on a board card > compact density hides the chip',
      ],
    },
  ],
  'ui/renderer_failure_reports.rs': [
    {
      why: 'On a page that never hears that the language could not be read, both files fail in it',
      cases: [
        'failure reports from the renderer, on a first launch > language/suggestion reports a system language that could not be read, and the app starts as it was',
      ],
    },
  ],
};

/** Differences that come from what an old file does for its next case on the same page. Each case in Rust has a page of its own. */
const CLEANED_UP = {
  'ui/ssh_settings.rs': [
    {
      broken: 'no key arrives',
      why: 'After each case the old file closes the settings with Escape',
      cases: [
        'shows an empty list and the ssh client it found',
        'asks for the ssh client again when the tab opens, past the answer main has kept',
        'adds a host through the fingerprint step and shows it connected',
        'choosing a key file > fills the path from the picker, and keeps Add host disabled until there is one',
        'choosing a key file > lands nowhere when Add host is cancelled while the file dialog is open, and a reopened form has no stale path',
        'stays closed when Cancel is pressed while the host key is still being read',
        'locks the address field of Add host while its key is being read, so the answer cannot land on another address',
        'locks the address field of a host edit while the new address\'s key is being read',
        'clears the password after a refused add, and keeps the rest of the form',
        'shows an unreachable host with ssh\'s words, and reconnecting clears it',
        'a host whose key changed > shows the key before and now, and trusts nothing until the user confirms',
        'a host whose key changed > trusts the fingerprint it showed, and closes',
        'asks before removing a host, and removing takes the row away',
        'address suggestions from the SSH config > suggests names from the config as you type, with the machine each one is, and a pick fills the address',
        'address suggestions from the SSH config > offers nothing for an address that is not a config name, and Continue is not covered by a list',
        'editing a host in place > saves a new name at once, with no key to trust',
        'editing a host in place > shows the new address\'s key first, and saves the address only once it is trusted',
        'editing a host in place > needs a new sign-in with a new address when the key Kangentic made was for the old one',
        'editing a host in place > keeps the form open with the reason in place when saving is refused, and drops the password',
      ],
    },
  ],
  'ui/mobile_devices_settings.rs': [
    {
      broken: 'half of the test ids are gone',
      why: 'The project that the old file makes for its other cases cannot be made, and this case has a page without one',
      cases: [
        'Mobile Devices settings tab > tab appears below the separator and is visible with no project open',
      ],
    },
  ],
  'ui/model_picker_aliases.rs': [
    {
      broken: 'no key arrives',
      why: 'It ends with the dialog closed for the next case, by Escape and Discard',
      cases: [
        'Model combobox with floating aliases > leads with the Latest group, keeps an unaliased family on top, and folds every version into one collapsed section',
        'Model combobox with floating aliases > a press outside the field commits typed "Opus" as the alias while focus stays in the field',
        'Model combobox with floating aliases > a field holding an older version opens with the section expanded and names the newer version',
        'Model combobox with floating aliases > a query that matches only a specific version opens the section on its own',
      ],
    },
    {
      broken: 'nobody can stop an event',
      why: 'It ends with the dialog closed for the next case, by Escape and Discard. Discard is moving there, so which of these fail is chance',
      cases: [
        'Model combobox with floating aliases > leads with the Latest group, keeps an unaliased family on top, and folds every version into one collapsed section',
        'Model combobox with floating aliases > a typed friendly name is committed when Shift+Tab moves focus out of the field',
        'Model combobox with floating aliases > a typed friendly name is committed when forward Tab walks focus out of the field',
        'Model combobox with floating aliases > a press outside the field commits typed "Opus" as the alias while focus stays in the field',
        'Model combobox with floating aliases > a field holding an older version opens with the section expanded and names the newer version',
        'Model combobox with floating aliases > a query that matches only a specific version opens the section on its own',
      ],
    },
    {
      broken: 'no labels and states',
      why: 'It ends with the dialog closed for the next case, by Escape and Discard',
      cases: [
        'Model combobox with floating aliases > leads with the Latest group, keeps an unaliased family on top, and folds every version into one collapsed section',
        'Model combobox with floating aliases > a typed friendly name is committed when Shift+Tab moves focus out of the field',
        'Model combobox with floating aliases > a typed friendly name is committed when forward Tab walks focus out of the field',
        'Model combobox with floating aliases > a press outside the field commits typed "Opus" as the alias while focus stays in the field',
        'Model combobox with floating aliases > a field holding an older version opens with the section expanded and names the newer version',
        'Model combobox with floating aliases > a query that matches only a specific version opens the section on its own',
      ],
    },
  ],
};

/**
 * What somebody looked at, with the reason why it is no difference: `{ spec, broken, text, why }`. `spec` is the new file, `broken` a name
 * in `BREAKS` and `text` the difference. For a case that no break makes fail, `broken` is `NO_BREAK` and `text` its name. For another number
 * of assertions it is `COUNTS`, and `text` has both numbers, so an entry ends when one of them changes. Any other difference keeps the
 * old file. An entry goes with the old file.
 */
const EXPLAINED = [
  ...Object.entries(NOT_BROKEN)
    .flatMap(([spec, groups]) => groups.flatMap(({ why, cases }) => cases.map((name) => ({ spec, broken: NO_BREAK, text: name, why })))),
  ...Object.entries(CLEANED_UP)
    .flatMap(([spec, groups]) => groups.flatMap(({ broken, why, cases }) => cases
      .map((name) => ({ spec, broken, text: `only the old one fails: ${name}`, why })))),
];

/** Why a difference is none between the cases, or nothing. */
export function explained({ spec, broken, text }, known = EXPLAINED) {
  return known.find((one) => one.spec === spec && one.broken === broken && one.text === text)?.why ?? null;
}

/** The cases that a play has no answer for. One that Playwright never reached has one, `not-run`. */
export function notPlayed(names, played) {
  return names.filter((name) => !played?.some((one) => one.name === name)).map((name) => `not played: ${name}`);
}

/** What is wrong with one play of a file on a page that is whole. `names` are the cases it has. */
export function roundProblems(names, played) {
  const cases = played ?? [];
  const wrong = cases.flatMap((one) => {
    if (one.status !== 'passed') return [`${one.status}: ${one.name}: ${one.errors[0]?.split('\n')[0] ?? ''}`];
    // The page stands still after it, so "nothing changed" is true for the wrong reason.
    const panic = panicOf(one);
    return panic ? [`passed on a page whose program had ended: ${one.name}: ${panic.split('\n')[0]}`] : [];
  });
  return [...wrong, ...notPlayed(names, cases)];
}

/** Why this proof cannot play a file, or nothing. */
export function cannotProve({ old }) {
  return old === VIEWER_SPEC ? 'it plays the page for canvases, and this proof has only the page of the app' : null;
}

/** The lists that name a file of the screen tests, each with the words it uses. */
export function namesInLists({ old, new: now }) {
  return [
    ['tests/app/tests-plan.json', `"${fileOf(old)}#`, `"${fileOf(now)}#`],
    ['tests/app/checks.json', `"tests/${old}"`, `"tests/${now}"`],
    ['tests/app/specs-left-out.json', `"${old}"`, `"${now}"`],
    ['scripts/port-ci/seconds.json', `"${old}"`, `"${now}"`],
  ];
}

/**
 * A list with the new name in place of the old one. A row of the plan goes on with the name of a case, and has it as the source of the old
 * file writes it, with `\'` for a quote. A file in Rust gives the name itself.
 */
export function renamed(text, before, after) {
  if (!before.endsWith('#')) return text.replaceAll(before, after);
  return text.split(before).map((part, index) => {
    if (index === 0) return part;
    const [name] = /^(?:[^"\\]|\\.)*/.exec(part);
    const said = JSON.parse(`"${name}"`).replace(/\\(['"`])/g, '$1');
    return after + JSON.stringify(said).slice(1, -1) + part.slice(name.length);
  }).join('');
}

/** Deletes the old file, and names the new one wherever the old one was named. */
export function move(pair) {
  for (const [name, before, after] of namesInLists(pair)) {
    const file = path.join(ROOT, name);
    fs.writeFileSync(file, renamed(fs.readFileSync(file, 'utf8'), before, after));
  }
  fs.rmSync(path.join(ROOT, fileOf(pair.old)));
  console.log(`${fileOf(pair.new)} has taken the place of ${fileOf(pair.old)}`);
}

export function readArguments(given) {
  const wishes = { words: [], workers: 3, only: null, write: null, join: null, move: null };
  for (let place = 0; place < given.length; place += 1) {
    const word = given[place];
    if (!word.startsWith('--')) wishes.words.push(word);
    else if (word === '--workers') wishes.workers = Number(given[place += 1]);
    else if (['--only', '--write', '--join', '--move'].includes(word)) wishes[word.slice(2)] = given[place += 1] ?? '';
    else throw new Error(`There is no option ${word}`);
  }
  if (wishes.move !== null) {
    if (!/^\d+$/.test(wishes.move)) throw new Error('--move takes the number of a run on GitHub that has proven the files');
    if (given.length > 2) throw new Error('--move takes nothing else. It moves what the run has proven, and no file by its name');
    return wishes;
  }
  if (![1, 2, 3].includes(wishes.workers)) throw new Error('--workers is 1, 2 or 3');
  if (wishes.only !== null && !BREAKS[wishes.only]) throw new Error(`--only is one of: ${Object.keys(BREAKS).join(', ')}`);
  if (wishes.write !== null && wishes.only !== null) throw new Error('--only plays a part of the proof, and nothing is proven by that');
  if (wishes.write === '' || wishes.join === '') throw new Error('--write takes a file, and --join a folder');
  if (wishes.words.length === 0) throw new Error('Name a file that is there in both kinds');
  return wishes;
}

/** The pairs that play on an app. */
const pairsOn = (app, pairs) => (app === 'port' ? pairs : pairs.filter((pair) => !isRustOnly(pair.new)));

const say = ({ problems }, text) => {
  if (!problems.includes(text)) problems.push(text);
};

/**
 * Has both files of each pair played, and writes down in `found` what differs, by the new file. `names` has the cases of each file, and
 * `playOnce(app, kinds, script)` gives back what each file answered. `leftOut` are the cases that nobody plays against the port, because they
 * cannot pass there in either file. They play on the original alone, so no broken page is tried on them, and they are named.
 */
export async function judge(pairs, found, { names, leftOut, playOnce, only = null, known = EXPLAINED, tell = console.log }) {
  const sayUnlessExplained = (pair, broken, text) => {
    const why = explained({ spec: pair.new, broken, text }, known);
    if (why) tell(`${pair.new}: ${text}. Explained: ${why}`);
    else say(found.get(pair.new), `${broken === NO_BREAK ? 'no break makes this case fail' : broken}: ${text}`);
  };
  const isPlayedOn = (app, pair, name) => app === 'original' || !leftOutEntry(leftOut, pair.old, name);
  const wantedOn = (app, pair, spec) => names.get(spec).filter((name) => isPlayedOn(app, pair, name));
  const casesOn = (app, pair, cases) => cases?.filter((one) => isPlayedOn(app, pair, one.name));

  const first = {};
  for (let round = 1; only === null && round <= ROUNDS; round += 1) {
    for (const app of ['port', 'original']) {
      const playing = pairsOn(app, pairs);
      if (playing.length === 0) continue;
      const kinds = round === 1 ? ['old', 'new'] : ['new'];
      const cases = await playOnce(app, kinds);
      if (round === 1) first[app] = cases;
      let count = 0;
      for (const pair of playing) {
        for (const kind of kinds) {
          for (const text of roundProblems(wantedOn(app, pair, pair[kind]), casesOn(app, pair, cases.get(pair[kind])))) {
            count += 1;
            say(found.get(pair.new), `round ${round}, ${app}, ${pair[kind]}: ${text}`);
          }
        }
        const old = casesOn(app, pair, first[app].get(pair.old));
        for (const text of countProblems(old, cases.get(pair.new))) sayUnlessExplained(pair, COUNTS, text);
      }
      tell(`Round ${round} on the ${app}: ${count} failed`);
    }
  }

  const unnoticed = new Map(pairs.map((pair) => [pair.new, new Set(wantedOn('port', pair, pair.new))]));
  for (const [name, script] of Object.entries(BREAKS)) {
    if (only !== null && only !== name) continue;
    const cases = await playOnce('port', ['old', 'new'], script);
    for (const pair of pairs) {
      const [old, now] = [pair.old, pair.new].map((spec) => casesOn('port', pair, cases.get(spec)) ?? []);
      // A file with no answer has no failed case either, and would look like one that noticed nothing.
      for (const [spec, played] of [[pair.old, old], [pair.new, now]]) {
        for (const text of notPlayed(wantedOn('port', pair, spec), played)) say(found.get(pair.new), `${name}, ${spec}: ${text}`);
      }
      const { differences, noticed } = compareBroken(old, now);
      for (const one of noticed) unnoticed.get(pair.new).delete(one);
      for (const text of differences) sayUnlessExplained(pair, name, text);
      tell(`${name}: ${pair.new}: both fail ${noticed.length} of ${now.length}, and differ in ${differences.length}`);
    }
  }
  if (only !== null) return;
  for (const pair of pairs) {
    const wanted = wantedOn('port', pair, pair.new);
    const left = [...unnoticed.get(pair.new)];
    Object.assign(found.get(pair.new), { unnoticed: left, tried: wanted.length, leftOut: names.get(pair.new).filter((name) => !wanted.includes(name)) });
    for (const text of left) sayUnlessExplained(pair, NO_BREAK, text);
  }
}

/** Plays the pairs, and gives back what it found of each: `{ old, new, problems, unnoticed, leftOut, tried, minutes }`. `tried` is on how many cases
 * the broken pages were tried. */
async function prove(pairs, { workers, only }) {
  const found = new Map(pairs.map((pair) => [pair.new, { ...pair, problems: [], unnoticed: [], leftOut: [], tried: 0, ms: 0 }]));

  for (const pair of pairs) {
    const why = cannotProve(pair);
    if (why) say(found.get(pair.new), `cannot be proven here, because ${why}`);
  }
  let playable = pairs.filter((pair) => !cannotProve(pair));
  const names = playable.length > 0 ? listCases(ROOT, playable.flatMap((pair) => [pair.old, pair.new])) : new Map();
  for (const pair of playable) for (const text of differentNames(names.get(pair.old), names.get(pair.new))) say(found.get(pair.new), text);
  playable = playable.filter((pair) => found.get(pair.new).problems.length === 0);

  if (playable.length > 0) {
    const program = rustProgram(ROOT);
    const pages = {
      port: process.env.PORT_SPEC_PAGE ?? pageFor(false),
      original: process.env.PORT_SPEC_ORIGINAL_PAGE ?? pageFor(true),
    };
    const output = path.join(ROOT, 'dist', 'port-spec', 'same-tests');
    const endTurn = takeTurn(path.join(ROOT, 'dist', 'port-spec'));

    /** Plays the files of these kinds once, and gives back the cases of each. */
    const playOnce = async (app, kinds, script = null) => {
      fs.rmSync(output, { recursive: true, force: true });
      fs.mkdirSync(output, { recursive: true });
      const before = script === null ? [] : [path.join(output, 'break.js')];
      if (before.length > 0) fs.writeFileSync(before[0], script);
      const playing = pairsOn(app, playable);
      const server = await startServer({ folder: pages[app], core: app === 'port', before });
      const environment = {
        PLAYWRIGHT_VITE_PORT: String(server.port),
        PORT_SPEC_PROGRAM: app,
        PORT_SPEC_DATE: SCREEN_DATE,
        PORT_SPEC_COUNT: '1',
        ...(script === null ? {} : { PORT_SPEC_QUICK: '1' }),
      };
      // A file that was played again has two lines, and the last one counts.
      const read = () => {
        const lines = fs.readFileSync(path.join(output, 'cases.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
        return new Map(lines.map(({ spec, cases }) => [spec, cases]));
      };
      try {
        if (kinds.includes('new')) await playRust({ root: ROOT, program, specs: playing.map((pair) => pair.new), fileOf, output, workers, environment });
        if (kinds.includes('old')) {
          const inNode = playing.map((pair) => pair.old);
          await play({ files: inNode, output, workers, environment });
          const cases = read();
          const ended = inNode.filter((spec) => (script === null ? isEndedByNode : didNodeEnd)(cases.get(spec)));
          if (ended.length > 0) {
            console.log(`Node ended by itself, so these are played again: ${ended.join(', ')}`);
            await play({ files: ended, output, workers, environment });
          }
        }
      } finally {
        await server.close();
      }
      const cases = read();
      for (const pair of playable) for (const kind of kinds) for (const one of cases.get(pair[kind]) ?? []) found.get(pair.new).ms += one.ms;
      return cases;
    };

    try {
      await judge(playable, found, { names, leftOut: readLeftOut(ROOT), playOnce, only });
    } finally {
      endTurn();
    }
  }
  return [...found.values()].map(({ ms, ...one }) => ({ ...one, minutes: Math.round(ms / 6_000) / 10 }));
}

/** Joins what the parts of a run left in a folder. A part that ended early left nothing there. */
function join(pairs, folder) {
  const written = fs.existsSync(folder) ? fs.readdirSync(folder, { recursive: true }).filter((name) => name.endsWith('.json') && path.basename(name) !== LIST) : [];
  const parts = written.map((name) => JSON.parse(fs.readFileSync(path.join(folder, name), 'utf8')));
  const list = joined({ root: ROOT, pairs, parts, commit: process.env.GITHUB_SHA ?? null });
  fs.mkdirSync(folder, { recursive: true });
  fs.writeFileSync(path.join(folder, LIST), `${JSON.stringify(list, null, 1)}\n`);
  return list;
}

/** Moves what a list calls proven, and says why any other file stays. Gives back how many proven ones it had to leave. */
export function moveProven(list, { pairFor, versionsHere, moveOne = move, say = console.log }) {
  let refused = 0;
  for (const one of list.files) {
    if (one.verdict !== 'proven') {
      say(`${one.new} stays: the run says "${one.verdict}"`);
      continue;
    }
    let why;
    let pair;
    try {
      pair = pairFor(one.new);
      why = pair.old === one.old ? whyItStays(one, versionsHere(pair)) : `the old file is ${pair.old}, and ${one.old} was proven`;
    } catch (error) {
      why = error.message;
    }
    if (why) {
      refused += 1;
      say(`${one.new} stays: ${why}`);
    } else moveOne(pair);
  }
  return refused;
}

async function main() {
  const wishes = readArguments(process.argv.slice(2));
  const known = { specs: allSpecs(ROOT), groups: readGroups(ROOT) };
  if (wishes.move !== null) {
    const { about, list } = fetchProof(wishes.move);
    const problem = runProblem(about, list);
    if (problem) throw new Error(problem);
    const refused = moveProven(list, { pairFor: (spec) => pairOf(spec, known), versionsHere: (pair) => versionsOf(ROOT, pair) });
    console.log(refused === 0 ? 'Same tests: moved' : `Same tests: ${refused} proven files are not moved`);
    return refused === 0 ? 0 : 1;
  }

  const pairs = wishes.words.map((word) => pairOf(word, known));
  if (wishes.join !== null) {
    const list = join(pairs, wishes.join);
    for (const line of listLines(list)) console.log(line);
    return list.files.every(({ verdict }) => verdict === 'proven') ? 0 : 1;
  }
  const files = await prove(pairs, wishes);
  if (wishes.write !== null) {
    fs.mkdirSync(path.dirname(path.resolve(wishes.write)), { recursive: true });
    fs.writeFileSync(wishes.write, JSON.stringify({ files }));
    return 0;
  }
  const problems = files.flatMap((one) => one.problems.map((text) => `${one.new}: ${text}`));
  for (const problem of problems) console.log(problem);
  const good = wishes.only === null ? 'proven' : 'no difference, and only a part was played';
  console.log(`Same tests: ${problems.length === 0 ? good : `${problems.length} differences`}`);
  return problems.length === 0 ? 0 : 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = await main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
}
