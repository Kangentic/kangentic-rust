# Rule: nothing personal and nothing private in a commit

This repo is written for a public reader. Once a commit is pushed, its files and its text are public the minute it lands, and
nothing takes that back: a fork keeps it, and GitHub still shows an old commit to whoever knows its hash. So a commit is
clean before it is made, not after.

## The rule

Never put these into a committed file, a file name, or the text of a commit, a pull request or an issue:

- **A person or a computer.** No user name, email or home folder (a real `C:\Users\<name>` or `/Users/<name>`), no name of a
  computer. Take a stand-in such as `C:\Users\dev` or `dev@example.com`, also in an example of what not to do.
- **A path that only this computer has.** Find it while the program runs (configDir, `app.getPath`, `__dirname`, variables).
- **A key, token or password,** and none that merely looks real.
- **Another project, client or employer,** their sites, or anything that says where a bug or a request came from.
  Describe the mechanism ("a web application firewall that rejects the `Electron/` token"), and leave out a URL, a file
  size or a page name that gives it away.
- **What was said inside.** The text of a commit gives the reason itself, and not who asked for it.
- **A weak spot** that somebody could misuse, in a comment, a test's name or a commit text, as long as a released version has it.
  Say what the code does now. Report one the way `SECURITY.md` says.
- **A recording of a real computer.** Record made-up input.

## Enforcement (self-maintaining)

- **Command (blocking):** `cargo tools public-scan` reads the text and the added lines. `/commit` runs it before each commit,
  `/pull-request` and `/merge-pull-request` before each push, and `.husky/pre-push` before a push by hand. The pull request runs it
  too. It names the place and never the words. The names of other projects are in a list outside the repo. Without that list it
  fails in a checkout that has the history before the clean start, and looks for all the rest in any other.
- **Test:** `crates/port-tools/repo-tools/tests/public_scan.rs` holds what it finds and what it lets through.
- **Review:** `/code-review` looks for what no pattern knows: a new client's name, where a bug came from. The `platform-guard`
  agent, started by hand, finds paths of one computer in code and tests.

## Scope

All committed files, and all text that goes to GitHub. Not gitignored files (`CLAUDE.local.md`, `.kangentic/`,
`kangentic.local.json`) or a developer's own settings outside the repo.
