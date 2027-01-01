// What scripts/port-check.mjs looks at: the unit tests that read the rules, docs, workflows and port scripts, and whether a change of
// the root Cargo.toml means that every crate has to be checked again.

/** How the names of those unit tests begin. The job on GitHub plays the same ones (scripts/port-ci/steps.mjs). */
export const REPO_TESTS = [
  'port-', 'original-', 'public-', 'bash-guard', 'review-verdict', 'board-turn-end-contracts', 'rules-index-parity', 'writing-style-characters',
  // What reads the pages of docs/. Not `artifact-platforms`: it asks for the list of 0.74.0, and the app knows more sites by now.
  // `cargo tools docs` compares that page with the app's own list.
  'okf-docs-conformance', 'docs-path-citations', 'docs-bundle', 'docs-links', 'mcp-tool-list-parity', 'readme-translations',
  'task-template-vars-parity', 'code-corpus',
  // What reads the files of tests/app/screens/.
  'ui-bundle', 'toast-negative-assertion', 'screen-test-stand-in', 'walkthrough-target-parity',
  // What reads the workflows, and the lists of tests that they share out.
  'ci-', 'release-workflow-gates', 'scheduled-workflows', 'test-value-budget', 'tested-tree', 'ui-shard-plan',
];

/** Whether a file is one of those tests. */
export const runsInPortCheck = (file) => file.startsWith('tests/unit/') && REPO_TESTS.some((name) => file.startsWith(`tests/unit/${name}`));

/**
 * Whether a file can change what the steps for the package of the phone app say (`protocolSteps` in scripts/port-ci/steps.mjs): the
 * package, the crate, their tests, the enum of the column roles, the scripts that play them, and the versions of their libraries.
 */
export const reachesProtocol = (file) => /^(?:packages|crates|tests\/unit)\/protocol\//.test(file)
  || /^scripts\/port-(?:protocol-types|record|originals|ci\/steps)/.test(file)
  || file === 'crates/shared/types/src/swimlanes.rs' || file === 'package-lock.json';

/** Each section's lines, without comments and blank lines. */
function sections(text) {
  const found = new Map();
  let lines = [];
  for (const line of text.split('\n').map((one) => one.trim())) {
    if (line === '' || line.startsWith('#')) continue;
    const header = /^\[+([^\]]+)\]+/.exec(line);
    if (header) found.set(header[1], lines = []);
    else lines.push(line);
  }
  return found;
}

/** The lines of a list of folders, such as `members`. */
const isFolder = (line) => /^"crates\/[^"]*",?$/.test(line);

/**
 * Three changes reach no crate that did not change itself. The checks build with the profiles `dev` and `test`, so
 * another profile is not in them. A crate that uses a new shared dependency names it in its own Cargo.toml. And one more
 * folder under `members` is a new crate.
 */
export function reachesEveryCrate(before, after) {
  const was = sections(before);
  const is = sections(after);
  return [...new Set([...was.keys(), ...is.keys()])].some((name) => {
    if (name.startsWith('profile.') && !/^profile\.(?:dev|test)(?:\.|$)/.test(name)) return false;
    const old = was.get(name) ?? [];
    const now = is.get(name) ?? [];
    if (name === 'workspace.dependencies') return old.some((line) => !now.includes(line));
    if (name === 'workspace') return old.some((line) => !now.includes(line)) || now.some((line) => !old.includes(line) && !isFolder(line));
    return old.join('\n') !== now.join('\n');
  });
}
