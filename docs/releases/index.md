# Releases

## Shipping a release

* [Deployment](deployment.md) - How an installer is made, how the app finds, checks and installs an update on each platform and why a package from this repository never looks for one, and what a release has to get right: one draft with every file, one macOS feed for both arches, signing, the Homebrew and winget channels, the SSH host program and rollback.
* [Making a release](releasing.md) - How a release of Kangentic is made in the desktop repo: what has to be true before, which settings and secrets it needs, how to start the workflow, what each of its jobs does and refuses, how to publish the draft, and what to do when a job fails.
* [Scheduled checks](scheduled-checks.md) - The workflows that run on a schedule to catch what breaks with no commit (a dead signing credential, an agent CLI release that changes what Kangentic reads, a published release that lost a file, a domain near its end date), what reads each one, what to do when one is red, and what is deliberately not checked.
* [Release smoke checklist](release-checklist.md) - The manual smoke test run against a packaged build with a real authenticated OpenCode CLI (create, plan, finish, resume, conversation continuity), the macOS launch overlay check, and what to do when a step fails.

## User-facing notices

* [In-app announcements](announcements.md) - How the desktop app polls announcements.json every 4 hours, filters entries by version, platform and expiry, counts unread ones on News in the app rail, shows them on an Announcements page, keeps a 50-entry local archive with per-entry read state, and how to publish or retract an entry safely.
