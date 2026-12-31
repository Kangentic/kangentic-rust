// The app's real window on Windows, for `node scripts/port-ci.mjs window [parts]`. Linux has it in the test container
// (`node scripts/port-box.mjs window`).
//
//   drive    crates/app/drive/drive.mjs: the board, the backlog, seven pages of the rail, and two restarts
//   panes    crates/app/drive/drive-panes.mjs: a Browser pane and the viewer of saved pages. Then once more with "graphics acceleration"
//            off in the settings
//   starts   crates/app/drive/drive-starts.mjs: the window that waits for the next start, and what the page keeps by itself
//   windows  crates/app/drive/drive-windows.mjs: the windows beside the main one
//   places   crates/app/drive/drive-places.mjs: the place, the language and the theme after a new start
//   covered  crates/app/drive/drive-covered.mjs: what goes on while other windows lie over the app. Its windows come in front of all others, so only
//            a computer of GitHub plays it
//   browser  the checks of the browser alone: each mode of `chromium_pane_check` that takes a minute, 
//            `chromium_session_check` and `chromium_page_check`
//   hand     window-hand.mjs: the title bar, the edges, the menus, the keyboard, files, dark mode and scaling, with the mouse and the keys
//            of the computer. So only a computer of GitHub plays it
//   soak     ten minutes of eleven busy pages. Its row on memory is red, as it is in Electron
//   front    crates/app/drive/drive-front.mjs: a minimized window, opened again and again, never takes the keyboard. It plays only when it is named,
//            because its program with the tools for developers takes minutes to build, and last of all
//
// The pages are built before, by `cargo run -p kangentic-app -- screens`. The workflows build them on Linux without the program, with
// `page.mjs app` and the example `build-page` of the viewer. None of the parts starts an agent. Only `hand` and `front`
// take the mouse and the keyboard, and `front` hides the windows of others, on a computer of GitHub alone. Each opens its
// windows one after the other. On a computer of GitHub all but `hand` play with a large screen and another program in front (`window-hand/at-a-desk.mjs`).
import path from 'node:path';

const PROGRAM = path.join('target', 'debug', 'kangentic-app.exe');
const CHECKS = path.join('target', 'debug', 'examples');
/** Of `chromium_pane_check`, in the order they are played. The last ones end a browser. */
const BROWSER_MODES = ['basics', 'edges', 'profiles', 'overlaps', 'covered', 'own', 'numbers', 'speed', 'restart', 'quiet', 'hang', 'crash'];

const driven = (label, script, ...words) => ({ label, command: 'node', args: [`crates/app/drive/${script}.mjs`, PROGRAM, ...words] });
const checked = (label, program, ...words) => ({ label, command: path.join(CHECKS, `${program}.exe`), args: words });

/** `pictures` is the folder for what a check leaves behind. */
const PARTS = {
  drive: (pictures) => [driven('the board', 'drive', path.join(pictures, 'drive'))],
  panes: () => [driven('panes', 'drive-panes'), driven('panes without the graphics card', 'drive-panes', '--without-graphics-card')],
  starts: (pictures) => [driven('starts', 'drive-starts', path.join(pictures, 'starts'))],
  windows: () => [driven('windows beside the main one', 'drive-windows')],
  places: () => [driven('places', 'drive-places')],
  covered: (_, isOnGitHub) => [driven('under other windows', 'drive-covered', ...(isOnGitHub ? ['--in-front'] : []))],
  browser: () => [
    ...BROWSER_MODES.map((mode) => checked(`the browser, ${mode}`, 'chromium_pane_check', mode)),
    checked('the browser, sessions', 'chromium_session_check'),
    checked('the browser, saved pages', 'chromium_page_check'),
  ],
  hand: (pictures) => [{ label: 'the hand of a person', command: 'node', args: ['scripts/port-ci/window-hand.mjs', PROGRAM, path.join(pictures, 'hand')] }],
  soak: () => [checked('the browser, soak', 'chromium_pane_check', 'soak')],
  front: (_, isOnGitHub) => [driven('minimized', 'drive-front', ...(isOnGitHub ? ['--rounds=3', '--alone'] : []))],
};
/** Only this program can open minimized. It takes the place of the one before, so the part that needs it plays last. */
const WITH_TOOLS = { label: 'the app with its tools for developers', command: 'cargo', args: ['build', '-p', 'kangentic-app', '--features', 'devtools'], stopsTheRest: true };

export const WINDOW_PARTS = Object.keys(PARTS);
/** Without a name all that ends in a few minutes. */
const usual = (isOnGitHub) => WINDOW_PARTS.filter((part) => !['soak', 'front'].includes(part) && (!['hand', 'covered'].includes(part) || isOnGitHub));

const atADesk = ({ label, command, args }) => ({ label, command: 'node', args: ['scripts/port-ci/window-hand/at-a-desk.mjs', command, ...args] });

export function windowSteps(names, pictures, { isOnGitHub = process.env.GITHUB_ACTIONS === 'true' } = {}) {
  const unknown = names.find((name) => !Object.hasOwn(PARTS, name));
  if (unknown !== undefined) throw new Error(`${JSON.stringify(unknown)} is no part of the window. The parts: ${WINDOW_PARTS.join(', ')}`);
  const asked = names.length > 0 ? names : usual(isOnGitHub);
  const parts = [...asked.filter((part) => part !== 'front'), ...asked.filter((part) => part === 'front')];
  const needsChecks = parts.some((part) => part === 'browser' || part === 'soak');
  const needsApp = parts.some((part) => !['browser', 'soak', 'front'].includes(part));
  return [
    { label: 'the browser', command: 'node', args: ['scripts/port-chromium.mjs', 'ready'], stopsTheRest: true },
    ...(needsApp ? [{ label: 'the app', command: 'cargo', args: ['build', '-p', 'kangentic-app'], stopsTheRest: true }] : []),
    ...(needsChecks ? [{ label: 'the checks of the browser', command: 'cargo', args: ['build', '-p', 'kangentic-app-window', '--example', 'chromium_pane_check', '--example', 'chromium_session_check', '--example', 'chromium_page_check'], stopsTheRest: true }] : []),
    ...parts.flatMap((part) => [
      ...(part === 'front' ? [WITH_TOOLS] : []),
      ...PARTS[part](pictures, isOnGitHub).map((step) => (isOnGitHub && part !== 'hand' ? atADesk(step) : step)),
    ]),
  ];
}
