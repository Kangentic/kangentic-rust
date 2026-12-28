# kangentic-glob

Whether a path fits a glob. It stands in for `path.matchesGlob` of Node 24, which is `minimatch` 10 with `brace-expansion`, for
globs without a `\`. No library for Rust knows all of those patterns.

- **The caller hands in** the glob, whether the case counts, and paths with `/` between their parts.
- **The recording** in `fixtures/` holds what Node answers. It is made on Windows, where the case does not count. Play it with
  `node scripts/port-record.mjs crates/libraries/glob/fixtures/record.ts --check`.

It draws nothing, so it has no example page. `crates/main/git/worktrees` uses it for the files a worktree gets a copy of.
