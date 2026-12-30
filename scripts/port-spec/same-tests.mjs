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

/**
 * What somebody looked at, with the reason why it is no difference: `{ spec, broken, text, why }`. `spec` is the new file, `broken` a name
 * in `BREAKS` and `text` the difference. For a case that no break makes fail, `broken` is `NO_BREAK` and `text` its name. For another number
 * of assertions it is `COUNTS`, and `text` has both numbers, so an entry ends when one of them changes. Any other difference keeps the
 * old file. An entry goes with the old file.
 */
const EXPLAINED = [
  // Enter sends the form on this page, so the page loads again a moment later. Whether a case has looked by then is chance: in other plays
  // both files fail it.
  ...[
    'knowledge graph > a follow-up carries the chat, and the earlier rows collapse',
    'knowledge graph > sends a question to Settings > Knowledge Graph when no answering agent is chosen, and keeps it',
    'knowledge graph > treats a chosen agent that cannot answer as not chosen',
    'knowledge graph > offers an answering effort that starts at the recommended level and clears with the agent',
    "knowledge graph > offers the chosen model's own effort levels for an agent that reports them per model",
    'knowledge graph > the detached window names where the answering agent is chosen, instead of opening a panel it lacks',
  ].flatMap((name) => ['old', 'new'].map((which) => ({
    spec: 'ui/knowledge_graph.rs',
    broken: 'nobody can stop an event',
    text: `only the ${which} one fails: ${name}`,
    why: 'the page loads again after Enter, and it is chance whether the case has looked by then',
  }))),
  {
    spec: 'ui/display_language.rs',
    broken: NO_BREAK,
    text: 'Settings > Language > sits last in the Core tier, right after Notifications, with the Languages icon',
    why: 'It touches nothing. With Language and Notifications the other way round in the app, both files failed at the same claim.',
  },
  {
    spec: 'ui/display_language.rs',
    broken: NO_BREAK,
    text: 'the first-launch language suggestion > raises nothing when there is no language to offer',
    why: 'It touches nothing. With an app that offered a language without being told of one, both files failed at the same claim.',
  },
  {
    spec: 'ui/conversation_viewer.rs',
    broken: NO_BREAK,
    text: "Conversation Viewer > the conversation always spans a task's entire lifecycle, regardless of which of its sessions is opened",
    why: 'It touches nothing. With other words in the lines between two sessions, both files failed at the same claim.',
  },
  {
    spec: 'ui/conversation_viewer.rs',
    broken: NO_BREAK,
    text: 'Conversation Viewer > a session divider reads in the display language, and an unknown divider text renders as it arrived',
    why: 'It touches nothing. With other words in the lines between two sessions, both files failed at the same claim.',
  },
  {
    spec: 'ui/conversation_viewer.rs',
    broken: NO_BREAK,
    text: 'Conversation Viewer > live-polling continues past the anchor session going suspended, once a new session for the same task is live',
    why: 'It touches nothing. With an app that threw the news of a live conversation away, both files failed at the same claim.',
  },
  {
    spec: 'ui/conversation_viewer.rs',
    broken: NO_BREAK,
    text: 'Conversation Viewer > a live poll answered with a delta appends the new turn and keeps the rows it already drew',
    why: 'It touches nothing. With an app that threw the news of a live conversation away, both files failed at the same claim.',
  },
  {
    spec: 'ui/conversation_viewer.rs',
    broken: NO_BREAK,
    text: 'Conversation Viewer > a turn that comes between two others in a live conversation moves the later one down, and no row covers another',
    why: 'It touches nothing. With an app that threw the news of a live conversation away, both files failed at the same claim.',
  },
  {
    spec: 'ui/conversation_viewer.rs',
    broken: NO_BREAK,
    text: 'Conversation Viewer > a search hit that anchors on a leading slash-command turn scrolls to the content after it, not the command',
    why: 'It touches nothing. With an app that never went to the hit, both files failed at the same claim.',
  },
  {
    spec: 'ui/conversation_route_tabs.rs',
    broken: NO_BREAK,
    text: 'Conversation window Route tabs > a Route of one column shows no tab row, the window as it always was',
    why: 'It touches nothing. With an app that always drew the tabs, both files failed at the same claim.',
  },
  {
    spec: 'ui/conversation_route_tabs.rs',
    broken: NO_BREAK,
    text: 'Conversation window Route tabs > a first route read that fails shows the whole conversation with no tab row',
    why: 'It touches nothing. With an app that always drew the tabs, both files failed at the same claim.',
  },
  {
    spec: 'ui/conversation_window_workspace_restore.rs',
    broken: NO_BREAK,
    text: 'conversation window persistence across a project switch > clearing the conversation signal directly (no project switch) leaves the window open',
    why: 'It touches nothing. With an app that closed the window when the name was taken back, both files failed at the same claim.',
  },
  {
    spec: 'ui/context_bar_tool_breakdown.rs',
    broken: NO_BREAK,
    text: 'ContextBar tool-call breakdown popover > getToolBreakdown is not called when popover is closed',
    why: 'It touches nothing. With an app that asked for the tools with each new number of calls, the list open or not, both files failed at the same claim.',
  },
  {
    spec: 'ui/dictation_live_chip.rs',
    broken: NO_BREAK,
    text: 'useDictation: a fresh mount > sends no prewarm(null) before config lands, then warms the saved config',
    why: 'It touches nothing. With an app that let the engine go before it had read the settings, both files failed at the same claim.',
  },
  {
    spec: 'ui/dictation_live_chip.rs',
    broken: NO_BREAK,
    text: 'useDictation: releasing the warm engine > a launch whose saved config has dictation off releases once config lands and never warms',
    why: 'It touches nothing. With an app that warmed the engine while dictation was off, both files failed at the same claim.',
  },
  {
    spec: 'ui/dictation_live_chip.rs',
    broken: NO_BREAK,
    text: 'useDictation: releasing the warm engine > turning dictation off after it warmed releases the warm engine',
    why: 'It touches nothing. With an app that never let the engine go once it was warm, both files failed at the same claim.',
  },
  {
    spec: 'ui/idle_toast.rs',
    broken: NO_BREAK,
    text: 'Agent Idle toast > no toast when the setting is off',
    why: 'It touches nothing. With an app that did not read the setting, both files failed at the same claim.',
  },
  {
    spec: 'ui/idle_toast.rs',
    broken: NO_BREAK,
    text: 'Agent Idle toast > no toast while the task detail window owns the terminal',
    why: 'It touches nothing. With an app that did not look who shows the terminal, both files failed at the same claim.',
  },
  {
    spec: 'ui/idle_toast.rs',
    broken: NO_BREAK,
    text: 'Auto-focus reads the same ownedSessionIds as the toast > a mobile-streamed session going idle does not steal the bottom panel, unlike the same session once unstreamed',
    why: 'It touches nothing. With an app that did not look who shows the terminal, both files failed at the same claim.',
  },
  {
    spec: 'ui/context_bar_tool_breakdown.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: ContextBar tool-call breakdown popover > the tool-calls trigger reads its count in its accessible name',
    why: 'The old cases share a page, and each first closes with Escape what the case before left open. Each new case has a page of its own.',
  },
  {
    spec: 'ui/context_bar_tool_breakdown.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: ContextBar tool-call breakdown popover > populated state: overridden mock returns rows and ByToolTable renders them',
    why: 'The old cases share a page, and each first closes with Escape what the case before left open. Each new case has a page of its own.',
  },
  {
    spec: 'ui/context_bar_tool_breakdown.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: ContextBar tool-call breakdown popover > populated popover lists tools by call count, most first',
    why: 'The old cases share a page, and each first closes with Escape what the case before left open. Each new case has a page of its own.',
  },
  {
    spec: 'ui/context_bar_tool_breakdown.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: ContextBar tool-call breakdown popover > a sort on a column that a refetch removes falls back to Calls, most first',
    why: 'The old cases share a page, and each first closes with Escape what the case before left open. Each new case has a page of its own.',
  },
  {
    spec: 'ui/context_bar_tool_breakdown.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: ContextBar tool-call breakdown popover > a refetch whose result-token read rejects keeps the Tokens column and its estimates',
    why: 'The old cases share a page, and each first closes with Escape what the case before left open. Each new case has a page of its own.',
  },
  {
    spec: 'ui/context_bar_popover.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: ContextBar model/effort popover > picking a different model fires IPC and updates pill optimistically',
    why: 'The old cases share a page, and each first closes with Escape what the case before left open. Each new case has a page of its own.',
  },
  {
    spec: 'ui/hotkeys_settings.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: Hotkeys settings tab > appears below the separator with the OS warning banner and group headers',
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/hotkeys_settings.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: Hotkeys settings tab > lists the header-click close binding with its default mouse button',
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/hotkeys_settings.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: Hotkeys settings tab > terminal (non-rebindable) rows are read-only with no capture input',
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/hotkeys_settings.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: Hotkeys settings tab > lists no row for opening a link, since a click on a link is a setting and not a hotkey',
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/hotkeys_settings.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: Hotkeys settings tab > flags a combo already in use by another app (probe)',
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/dictation_worker_unavailable.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: DictationTab: worker-unavailable banner > shows the crash message with the worker error in parentheses',
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/dictation_worker_unavailable.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: DictationTab: worker-unavailable banner > shows the crash message with no parentheses when there is no worker error',
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/dictation_worker_unavailable.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: DictationTab: model list > is shown when the worker is available and a model is picked',
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/dictation_worker_unavailable.rs',
    broken: 'no key arrives',
    text: 'only the old one fails: DictationTab: model list > is absent when the worker is unavailable, even with a model picked',
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/dictation_worker_unavailable.rs',
    broken: 'no key arrives',
    text: "only the old one fails: DictationTab: a long download error stays behind its line's info tip > names the failure on its line, keeps the whole error on the info tip, and overflows neither the tile nor the scroller",
    why: 'The old one ends with an Escape that closes the settings for the case after it, on the same page. Each new case has a page of its own. That Escape closes the settings is a case of combobox_escape_layering.',
  },
  {
    spec: 'ui/graphics_recovery.rs',
    broken: NO_BREAK,
    text: 'Settings > Performance > says nothing when the user turned it off themselves',
    why: 'It touches nothing. With an app that explained the switch also to whoever had turned it off, both files failed at the same claim.',
  },
  {
    spec: 'ui/idle_hint_activity_log.rs',
    broken: NO_BREAK,
    text: 'ActivityLog - IdleHint event rendering > Activity tab button is visible when a running session exists',
    why: 'It touches nothing. With an app that had no Activity tab while an agent ran, both files failed at the same claim.',
  },
  {
    spec: 'ui/kimi_subagent_activity_log.rs',
    broken: NO_BREAK,
    text: 'ActivityLog - SubagentStart and SubagentStop rendering > Activity tab button is visible when a running session exists',
    why: 'It touches nothing. With an app that had no Activity tab while an agent ran, both files failed at the same claim.',
  },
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
