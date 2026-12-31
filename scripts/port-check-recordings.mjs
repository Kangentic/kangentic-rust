// Which recordings scripts/port-check.mjs plays again.
//
// A recording runs the original, and `src/` never changes. So its answers can only change with the recorder of its crate,
// with what that borrows from another crate or from a folder of tests/, and with the scripts that play it. The package of the phone app is
// not frozen, and the recorder of crates/protocol plays it. A change of the Rust code
// reaches none of them: the crate's own tests compare that with the recordings.

/** What a recorder can read of a file: the crate whose recorder or examples it is in, a folder as 'tests/fixtures', or nothing. */
function sourceOf(file) {
  if (file.startsWith('packages/protocol/')) return 'protocol';
  return (/^crates\/((?:[^/]+\/)*?[^/]+)\/(?:fixtures|examples)\//.exec(file) ?? /^(tests\/[\w-]+)\//.exec(file))?.[1];
}

/** The ends of the crates' folders, and the folders of tests/, that a recorder borrows from, by the paths in its files. */
function borrowedFrom(text) {
  return [/(?:\.\.\/)+([\w-]+(?:\/[\w-]+)*?)\/(?:fixtures|examples)\//g, /(?:\.\.\/)+(tests\/[\w-]+)\//g]
    .flatMap((path) => [...text.matchAll(path)].map(([, name]) => name));
}

/**
 * `recorders` are the folders below crates/ that have a fixtures/record.ts, `folders` those of all crates, and `textOf`
 * gives all code in the fixtures of one, or an empty text. A path in a recorder says only the end of a crate's folder, so
 * each crate with that end counts.
 */
export function recordingsToPlay({ recorders, folders = recorders, changed, textOf }) {
  if (changed.some((file) => /^scripts\/port-(?:record|originals)/.test(file))) return [...recorders];
  const touched = new Set(changed.map(sourceOf).filter(Boolean));
  if (touched.size === 0) return [];
  const borrows = new Map();
  const reaches = (name, seen) => {
    if (touched.has(name)) return true;
    if (seen.has(name)) return false;
    seen.add(name);
    if (!borrows.has(name)) borrows.set(name, name.startsWith('tests/') ? [] : borrowedFrom(textOf(name)));
    return borrows.get(name).some((end) => reaches(end, seen) || folders.some((other) => other.endsWith(`/${end}`) && reaches(other, seen)));
  };
  return recorders.filter((name) => reaches(name, new Set()));
}
