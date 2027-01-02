---
type: Reference
title: PR connector model
description: The PrConnector contract, the DetectedPr and ResolvedPr shapes, PrResolveOptions, the viewer-relative merge readiness values, the CI check listing and log cut that Send to agent uses, the resolver error types including a missing sign-in, why Create pull request is offered but off, the PR pill's Connect line, and the registry's remote-ownership dispatch that stops a missing CLI from wiping a PR link.
tags: [pull-requests, connectors, registry, merge-readiness]
sources:
  - resource: crates/main/pr/src/shared/connector.rs
  - resource: crates/main/pr/src/shared/errors.rs
  - resource: crates/main/pr/src/shared/dispatch.rs
  - resource: crates/main/pr/src/shared/disambiguate.rs
  - resource: crates/main/pr/src/shared/base_history.rs
  - resource: crates/main/pr/src/registry.rs
  - resource: crates/main/pr/src/shared/ci_log_tail.rs
  - resource: crates/main/pr/src/shared/remote_url_path.rs
  - resource: crates/main/pr/src/failed_checks.rs
  - resource: crates/main/pr/src/agent_delivery.rs
  - resource: crates/main/git/worktrees/src/git/git_remotes.rs
  - resource: crates/shared/types/src/pull_requests.rs
    title: PRState, PRMergeReadiness, PRHead
  - resource: crates/main/pr/src/adapters/
  - resource: crates/renderer/stores/app/src/pr_sign_in.rs
  - resource: crates/renderer/components/backlog/src/connect/after_sign_in_saved.rs
---
# PR connector model

Kangentic links each task to its pull request and keeps that link fresh: it detects a PR from terminal scrollback, authoritatively resolves the PR's state through the hosting provider (a CLI for GitHub and Azure DevOps, REST with the Import sign-in for GitLab and Bitbucket), and persists `pr_url` / `pr_number` / `pr_state` on the task so the board can show it, plus `pr_merge_readiness` (would a Merge click succeed right now) where the provider can judge it. GitHub, Azure DevOps, GitLab and Bitbucket are wired today, and every provider is wrapped behind a common `PrConnector` interface so detection and resolution logic stays isolated to a single folder per platform.

Which connector answers is decided by the repository's git remote, not by array order: see [Ownership and dispatch](#ownership-and-dispatch), which is what lets a second provider exist without the first one pre-empting it.

This doc covers the connector system and how to add a new hosting provider ([Connector Status](#connector-status)). The confidence ladder that picks the strongest anchor is in [PR linking](pr-linking.md#the-confidence-ladder), and the background refresh (an on-open sweep, then a per-PR queue) is in [PR refresh and scheduler](refresh-and-scheduler.md).

## Layout

```
crates/main/pr/src/
  shared/                  # PrConnector contract + platform-agnostic errors
    connector.rs
    errors.rs
    dispatch.rs            # ownership gate + degrade deferral (the dispatch rules)
    disambiguate.rs        # pick one PR among inferred candidates (all four)
    base_history.rs        # drop a commit-tier candidate that only shares base history (GitHub, GitLab, Bitbucket)
    remote_url_path.rs     # split and join of a remote URL's repository path
    ci_log_tail.rs         # cut a check's log
  adapters/
    github/                # GitHubConnector (gh CLI); remote.rs: host/owner/repo, gh --repo / GH_REPO
    azure_devops/          # AzureDevOpsConnector (az CLI); remote.rs: org/project/repo, the provider gate
    gitlab/                # GitLabConnector (REST through the GitLab board client)
    bitbucket/             # BitbucketConnector (REST through the Bitbucket board client, Cloud and Data Center)
  registry.rs              # the connectors + platform-agnostic dispatch API
  linking.rs, linking/     # confidence ladder + persist (the backbone)
  link_reset.rs            # a To Do move forgets the task's PR
  identity.rs              # the PR identity columns (the To Do reset and the Backlog sweep share them)
  refresh.rs               # on-open sweep, eligibility, and the queue's due-PR picker
  refresh_scheduler.rs     # per-project queue: each PR 2 min after its last check

crates/main/git/worktrees/src/git/git_remotes.rs  # cached `git remote -v` read (provider-agnostic)
```

The pattern intentionally mirrors `crates/main/boards/adapters/` and `crates/main/agent/adapters/` (one folder per provider, a central registry, no provider-specific branching in shared code). See [Board Integration](../boards.md) for the analogous board-import system.

## PrConnector Interface

The trait is `PrConnector` in `crates/main/pr/src/shared/connector.rs`. An optional method answers
`None` when the connector has no such method.

Every hosting provider implements this contract. The registry calls it without knowing which providers are registered.

| Member | Required | Purpose |
|--------|----------|---------|
| `name` | yes | Platform name for logging (e.g. `"GitHub"`). |
| `matches_remote(remote_urls)` | yes | Whether this connector OWNS the repository behind these git remote fetch URLs (`origin` first). Pure: no subprocess, no network. Required rather than optional because a connector with no gate is eligible on every remote, and an everywhere-eligible connector that cleanly misses produces a clean `not-found` - which is exactly what makes the linker CLEAR a task's PR link. |
| `matches_command(command_detail)` | yes | Whether a Bash command detail looks like a PR command for this platform (drives activity flagging). |
| `extract(scrollback)` | yes | Extract a PR URL + number from raw PTY scrollback text (no network). Returns the most recent match. |
| `resolve_for_branch(repo_cwd, branch_name, base_branch, options)` | optional | Authoritatively resolve the PR for a branch via the platform API. `repo_cwd` is the checkout whose remotes identify the repository. Each adapter decides how the CLI finds that repository. Returns none when no PR matches the head ref; fails with `PrError::Unavailable` when the CLI is unavailable, and `PrError::Transient` when it fails for a moment or its output could not be read. `options` is the `PrResolveOptions` below. |
| `resolve_by_number(repo_cwd, pr_number, options)` | optional | Resolve a PR by its number, the most exact anchor and immune to branch renames. Used to refresh an already-linked PR's state. `options` is the `PrResolveOptions` below. |
| `pull_request_repository(url)` | optional, with the two below | The repository a PR URL of this platform lives in, as a key `remote_repository` also produces, or none when the URL is not this platform's PR. Pure. `is_foreign_pull_request` in `registry.rs` compares the two to tell a PR the task sent to another repository from one in its own (see [PR linking](pr-linking.md#a-pull-request-in-another-repository)). |
| `remote_repository(remote_url)` | optional, with the others | The same key for one git remote fetch URL, or none when this connector does not own it. Pure. A connector implements all three of these members or none. |
| `resolve_by_url(url, repo_cwd, options)` | optional, with the others | Resolve a PR by its URL alone, in the repository the URL names rather than the checkout's. The linker uses it for a foreign PR, which it never replaces or clears. |
| `resolve_by_commit(repo_cwd, commit_sha, branch_hint, options)` | optional | Resolve the PR associated with a commit SHA, an immutable anchor that survives worktree deletion and branch renames. `branch_hint` disambiguates when a commit belongs to several PRs. The commit tier cannot judge merge readiness on any shipped connector, so of `options` it reads only `lookup_caller`, for the error report. |
| `verifies_commit_ownership()` | required WITH `resolve_by_commit` | False by default. Declares that a `resolve_by_commit` hit proves the commit is that PR's OWN work rather than history it inherited from its base. `commit_anchor_self_verifies` requires it from every commit-capable owning connector, so omitting it switches the commit tier OFF for that repo rather than defaulting it on. Declare it only if the connector establishes ownership itself (see the commit tier in [GitHub connector](github.md) and [Azure DevOps connector](azure-devops.md)). |
| `list_checks(repo_cwd, pr_number)` | optional | The PR's CI checks as `PRChecks` (`checks` plus `checksPageUrl`), one normalized `PRCheck` each: an opaque `id`, `name`, `group` (the workflow or pipeline), its own `url`, a `status` of `passed`, `failed`, `pending` (queued or running) or `skipped`, and `hasLog`. A superseded re-run of the same check is dropped. `list_pr_checks` in `registry.rs` routes it to the owner of the repository's PRIMARY remote, through `select_owning_connectors` rather than `dispatch_resolve`, which is typed to `ResolvedPr`. A connector without it means "no checks", never an error. The Changes panel's Pull request section reads it, and so does a paired phone's `read-diff` `pull-request-checks` action ([Capability verbs](../mobile-bridge/capability-verbs.md)). |
| `fetch_check_log(repo_cwd, pr_number, check, max_units)` | optional | One failed check's log, cut by `tail_raw_log` / `tail_to_last_error` (`shared/ci_log_tail.rs`): the lines up to the LAST `##[error]` line (GitHub Actions and Azure Pipelines both mark errors that way and both end a failed step with runner cleanup), at most `max_units` UTF-16 units, ANSI free, `[earlier lines cut]` in front when it had to drop lines. Each connector passes its own line-prefix strip; the runner timestamp strip (`strip_log_timestamp`) is shared. None when the check has no readable log. Send to agent (`failed_checks.rs`) reads it, at most 6,000 units for each check. |
| `create_pull_request(repo_cwd, input)` | optional | Create a pull request (`PrCreateInput`: `head`, `base`, `title`, `body`, `draft`) and return its number and URL. `create_pull_request` in `registry.rs` routes it to the owner of the PRIMARY remote, and `create_pull_request_availability` says whether that owner can (`canCreate`) and, when it can, why it would refuse right now (`blocked`, from `create_blocked_reason` below). `canCreate` is what offers the action, along with the branch having something its base lacks. A platform's own refusal (no commits between the branches, an existing pull request) fails with `PrError::CreateRefused` with the CLI's stderr, which goes to the agent. A missing or signed-out CLI fails with `PrError::Unavailable` and a network failure `PrError::Transient`, which the user sees. Called by [Git actions](../../architecture/worktrees/git-actions.md). |
| `create_blocked_reason(repo_cwd)` | optional | Why this connector's Create would be refused before it is tried, as a `PRCreateBlock` (`crates/shared/types/src/pull_requests.rs`): `{ kind: 'sign-in-missing' \| 'sign-in-read-only', provider }`, where `provider` is the connector's `name()`. None when nothing blocks it, and when the connector cannot tell: an unknown never blocks, because the create's own refusal still names the fix. `GitWorkState.createPullRequestBlocked` carries it, and the Changes panel's next step and the Create pull request menu item stay on screen, off, with the fix in their tooltip. GitLab and Bitbucket implement it; a CLI connector's sign-in is the CLI's. |
| `sign_in_missing_for(pr_url)` | optional | The host's name ("Bitbucket") when Kangentic holds no sign-in for the server the pull request at `prUrl` lives on, or holds one the host last answered 401 for; else none. Saved state and the connector's own last answer only, never a network wait. `pull_request_sign_ins_missing` in `registry.rs` asks the connector whose `extract` claims each link, dedupes the links, and reports a failure and leaves that link out. The page's store (`pr_sign_in.rs`) batches the asks, re-asks one link as a PR pill's tip starts to open, and re-asks all of them after a Connect dialog saves; the pill's tip then adds "Connect `<host>` in Backlog > Import Tasks". GitLab and Bitbucket implement it. |
| `commit_web_url(remote_urls, sha)` | optional | The commit's page on the platform's web host, built from the remote URLs alone: pure, no subprocess, no network, none when this connector does not own the remote. `commit_web_links` in `registry.rs` calls it on the connector that claims the repository's PRIMARY remote, and `git:commitGraph` and `git:taskChanges` stamp the result on each commit the remote has, which is what the Changes panel's History hashes link to. GitHub builds it from the parsed host, owner and repo (https, scp-style, ssh://, and GitHub Enterprise remotes); Azure DevOps constructs it as it does the PR URL, since the API returns no web link; GitLab is `<origin>/<path>/-/commit/<sha>`; Bitbucket is the repository's web page plus `/commits/<sha>`. |
| `head_repository_url(origin_url, repository)` | optional | The git URL of a fork PR's head repository, built from origin's URL with its repository path swapped for `repository` (the `PRHead.repository` this connector reported), so the push and fetch use origin's protocol, host and sign-in. Pure, none when it cannot be built. The shared split and join is `remote_url_path.rs`. `pull_request_head_location` in `registry.rs` calls it on the owner of the PRIMARY remote, and returns a remote's name instead when one already points at that repository (compared through `remote_repository`). [Git actions](../../architecture/worktrees/git-actions.md) pushes and pulls there. All four connectors implement it: GitHub, GitLab and Bitbucket swap the `owner/repo` (or the project's full path) at the end of the URL; Azure DevOps swaps the https URL's `<project>/_git/<name>`, or the ssh URL's last `<project>/<name>`. |

### Verb taxonomy

The subsystem uses a consistent verb prefix across modules:

- `detect*` - parse a PR reference from text / scrollback (no network).
- `resolve*` - authoritative provider lookup (CLI / API).
- `link*` - resolve then persist to a task (see `linking.rs`).
- `refresh*` - bulk re-link across a project (see `refresh.rs`).

### `DetectedPr`

Result of a no-network detection (`extract`).

| Field | Required | Purpose |
|-------|----------|---------|
| `url` | yes | The full PR URL parsed from text. |
| `number` | yes | The PR number parsed from the URL. |

### `ResolvedPr`

Result of an authoritative API resolve. Richer than `DetectedPr` because it comes from a structured query rather than scrollback text.

| Field | Required | Purpose |
|-------|----------|---------|
| `url` | yes | The PR URL. |
| `number` | yes | The PR number. |
| `state` | yes | Normalized `PRState` (`'open' \| 'draft' \| 'merged' \| 'closed'`). |
| `base_ref_name` | optional | The PR's base branch, used to prefer a base-matching candidate during disambiguation. |
| `updated_at` | optional | Last-updated timestamp, used as the final tiebreak when several PRs match. |
| `head` | optional | `PRHead` (`crates/shared/types/src/pull_requests.rs`): the head commit `sha` as the host reports it (Bitbucket Cloud's is 12 characters, so it is never compared for equality), the head `branch`, the head `repository` as a host path, null for a PR whose head is in the base repository and `UNNAMED_FORK_REPOSITORY` for a fork the host no longer names (a deleted one), which `pull_request_head_location` places nowhere so nothing is pushed, pulled or published for it, and `maintainerCanPush`, false only when the host says the viewer cannot push to the fork, null when it does not say. Omitted when the tier did not read it. The linker stores it on the task ([PR linking](pr-linking.md)). |
| `merge_readiness` | optional | Normalized `PRMergeReadiness` (`'ready' \| 'failing' \| 'blocked' \| 'conflicting' \| 'queued' \| 'running' \| 'unknown'`) when this resolve could judge it. Omitted means the tier or connector cannot determine it and the linker keeps the stored verdict; it never means "not ready". `unknown` is a real answer (the platform has no verdict yet); see "Merge readiness" below for how the linker treats it. |

### `PrResolveOptions`

The per-resolve settings the generic layer forwards from project config, read once per resolve in `link_pr` (off the same effective-config read as the default base branch) and handed unchanged to every readiness-capable tier. The generic layer never inspects them and a connector never reads config itself.

| Field | Purpose |
|-------|---------|
| `bypass_counts_as_ready` | `git.prBypassCountsAsReady`, default on. Count the viewer's own merge bypass as `ready`. GitHub is the connector that pays for it: one `gh api graphql` probe per PR still waiting on a required review, whether GitHub calls that `BLOCKED` or `BEHIND` (every check settled green), never one per open PR per check, and the answer folds that PR to `ready`. A viewer the probe refuses on a branch with no classic rule falls through to REST reads of the branch's rulesets, cached per base. Both paths read the base branch's required checks, so whatever the bypass says, a failed one still reads `failing`, one in flight `running` or `queued`, and one not yet reported `queued`. Azure DevOps ignores it. |
| `lookup_caller` | Who asked (`PrLookupCaller`: `refresh_poll`, `link_pass`, `person`, `agent`), from `link_pr`'s `caller` option. It changes no answer. All four connectors hand it to their client's ladder reads, and a read whose reply is a code defect sends it in the report, at `warning` for a background caller (`docs/telemetry/error-reporting.md`, the `pr` source). |

`bypass_counts_as_ready` comes out of one mapper, `pr_resolve_options_from_git_config` in `linking/entry.rs`, which the linker's own sweep and the MCP command context share, as an explicit boolean. The mapper is the reason a background sweep and an agent-triggered resolve can never write different verdicts for the same PR. The empty-options fallbacks (no project path, an unreadable config) leave even the default-on `bypass_counts_as_ready` off, which is the safe direction: the PR reads `blocked`, GitHub's own answer.

Branch policies are not an option. It was once `git.prEvaluateBranchPolicies`, off by default for its cost, and with it off an Azure PR never read `ready` at all, only `unknown`, so a chip that meant "Merge would succeed" on GitHub meant nothing on Azure. A connector whose verdict needs a call of its own to include policy (Azure DevOps) now always makes it, and the refresh queue's pacing bounds what that costs.

### Merge readiness

**Mergeable is not safe to merge.** GitHub `mergeable: MERGEABLE` and Azure `mergeStatus: succeeded` both mean "no merge conflicts" and nothing else; reviewer minimums and required checks live in a different field on GitHub (`mergeStateStatus`, `reviewDecision`) and a different API on Azure (policy evaluations). The normalized enum is pinned to one user-visible promise: **`ready` means clicking Merge right now would succeed.** It is a separate field from `PRState`, which stays the gate for every terminal-state short-circuit, and it is not a boolean: `unknown` ("we asked, the platform does not know yet") is distinct from a null column ("never checked").

Two values name a merge that would not succeed YET because a blocking check has not finished: `queued` (waiting for a runner, or on GitHub for a required check to report at all) and `running`. They keep the promise (Complete or Merge is disabled right now) while telling the user why in a way `blocked` cannot, and the precedence is the same on both hosts: a failed check, or a rejected or broken build or status policy, is `failing`, the one verdict an agent can fix (it outranks a check still running, since nothing still running can unblock one that failed); else a rejected policy of any other kind (a reviewer, unresolved comments) is `blocked`; else a blocking check in flight is `running` (any running) or `queued`, EVEN IF a review is still required, so the chip tracks CI while it runs and flips to `blocked` when only the review remains; else a waiting or required review is `blocked`; else `ready`. Only blocking checks count: Azure filters on `isBlocking`, and GitHub reads its check rollup only where the answer can change the verdict, meaning `mergeStateStatus` is `BLOCKED` or `BEHIND`, or a review is still required on a PR that would otherwise read `ready`. "Waiting for reviewers" reads `blocked` on both hosts (GitHub's `REVIEW_REQUIRED`; Azure's two reviewer policy types, matched by type id). `failing` is the one place the promise bends: a GitHub `UNSTABLE` PR (a failed check that is NOT required) would merge, but it reads `failing` rather than `ready`, because the pill is red for "an agent can fix this" and that check still failed.

**The verdict is read for the viewer.** With `git.prBypassCountsAsReady` on (the default), a GitHub PR still waiting on a required review, which GitHub reports as `BLOCKED` or as `BEHIND` once a sibling PR lands and leaves it behind the base, is `ready` when the resolving user's own bypass would merge it (`viewerCanMergeAsAdmin`, or a bypass of every ruleset that can stop the merge), because the board's Merge column merges exactly those states with `gh pr merge --admin` once every check is green. The outstanding review is required in both: a `BEHIND` PR that is already approved does not fold, for the same reason an approved `BLOCKED` one does not. Unlike `pr_state`, `pr_merge_readiness` is therefore VIEWER-RELATIVE: two people running Kangentic against the same repository can correctly see different chips on the same PR, and that is not a bug. The fold never reaches past a check: a failed rollup reads `failing`, and an in-flight, absent, or inconclusive one keeps `blocked`, and so does a rollup missing any check the base branch requires, since the bypass is a capability that reads `true` on a red PR too (observed live against a PR with a `FAILURE` check run).

Each connector folds its own platform vocabulary into the enum inside its adapter; the raw fields are fetched by the shared board clients (the `github-issues` and `azure-devops` board crates) and carried raw on the item shapes, typed as unions of the values this code knows and never mapped there, so the board importers carry no PR semantics. No platform enum value leaves its adapter folder.

## Error Types

They are in `PrError`, `crates/main/pr/src/shared/errors.rs`.

All four errors are platform-agnostic (a module with no connector imports) so `linking.rs` and the git actions can catch them without importing any provider-specific error type. Connectors translate their own errors (e.g. `BoardError::CliUnavailable`) into these.

| Error | Meaning | Caller behavior |
|-------|---------|-----------------|
| `PrError::Unavailable` | The resolver could not CHECK. Four paths reach it for every provider: the CLI is missing or unauthenticated; no connector matches the remote; the remotes could not be read at all; an owning connector implements no resolver of that kind. | Degrade to `detect_pr` scrollback scraping; preserve any existing link; log a hint (see [Persist and degrade behavior](refresh-and-scheduler.md#persist-and-degrade-behavior)). |
| `PrError::SignInRequired` | A failure that counts as unavailable (`is_unavailable`) and whose fix is to connect the server in Backlog > Import Tasks: the connector reads with a sign-in Import saved, and there is none for this host, or the host refused it. Carries `host`. GitLab and Bitbucket answer it. | Everything `PrError::Unavailable` gets. `list_task_pr_checks` also turns it into `{ checks: [], checksPageUrl: null, signInRequired: { host } }`, and the Changes panel's Pull request section shows "Connect `<host>` in Backlog > Import Tasks" in place of checks. |
| `PrError::Transient` | Resolution failed transiently (network / 5xx / rate-limit / timeout) rather than because there is no PR, or the CLI's answer could not be read (see below). | Preserve the existing link and report `transient-error` instead of `not-found`. |
| `PrError::CreateRefused` | A `create_pull_request` call reached the platform and was refused (no commits between the branches, a branch policy, a malformed base). Carries the CLI's own output. A missing or signed-out CLI and a network failure are the two errors above, never this one. | Create pull request sends it to the task's agent with the title and body, as it does a failed hook, rather than showing a toast (see [Git actions](../../architecture/worktrees/git-actions.md#failures)). |

**An unreadable CLI answer.** A PR read whose output will not parse (it is not JSON), or that fails on a defect of the client's own while reading a field, never answers "no PR". An answer with nothing in it, from a program that ended well, is checked first (`is_empty_cli_answer`). It is not reported, and the client returns the provider's transient error, "The GitHub CLI answered with nothing. Try again." or "The Azure DevOps CLI answered with nothing. Try again.", so the link stays. Both clients send every other such failure through one helper, which reports it (`report_unclassified_defect`, `crates/main/boards/shared/src/shared/unclassified_defect.rs`) and returns the provider's transient error with a fixed message. The connectors map that to `PrError::Transient`. The branch is load-bearing: the error would otherwise be absorbed inside the connector, so the linker's `failed` flag could not see it, and the `not-found` default would clear the task's link on a background refresh. That is how Sentry DESKTOP-6J and DESKTOP-6H cleared links on GitHub, which had no such branch until then. The decision rests on the error's class alone, not on whether the report was sent, so a repeat in the same run, which the reporter's latch keeps silent, keeps the link too. The checks read and the job and build log reads fail the same way, so the Checks list keeps what it last showed rather than reading as "no checks".

One cause is known, measured in a preview: with `GH_FORCE_TTY` or `CLICOLOR_FORCE` set, gh colors its `--json` output even into a pipe, and every read fails. The GitHub client starts every gh run without those two variables, so a machine that sets them for its own shell still gets output these reads can parse. That changes what gh is asked for. Nothing repairs an answer gh already gave: output that still will not parse takes the path above.

## Registry

`crates/main/pr/src/registry.rs`

The app makes one `PullRequestRegistry` with the four connectors, in this order: GitHub, Azure DevOps,
GitLab, Bitbucket. The first that recognizes a text wins. There is no provider-name branching in it
(mirrors `.claude/rules/agent-adapters-boundary.md`).

| Function | Purpose |
|----------|---------|
| `matches_pr_command()` | True if any connector recognizes the Bash command as a PR command. |
| `detect_pr()` | Try every connector's `extract` against scrollback; return the first match. |
| `resolve_pr_for_branch()` | Dispatch to the connectors that own this repo's remote, forwarding `options` (`PrResolveOptions`) untouched. |
| `resolve_pr_by_number()` | Same, for an explicit PR number, except that it is refused the secondary-remote fallback (see step 2 below). A caller that only needs the PR's state (`local_only_commits.rs`) passes default options. |
| `resolve_pr_by_commit()` | Same, for a commit SHA. |
| `commit_anchor_self_verifies()` | True only when every commit-capable connector that owns this repo's remote verifies commit ownership itself. Picks owners the way `resolve_pr_by_commit` does, answers false on any uncertain path, and never throws. |

### Ownership and dispatch

`shared/dispatch.rs` holds the rules. The invariant it exists to protect:

> A clean `not-found` may only be reported when a connector that actually OWNS this remote ran cleanly. Any path where an unavailable connector is skipped and the surviving connectors all miss must still return a degraded status, never a clean miss.

This matters because a clean miss is destructive: the linker reads no result with no degrade as "confidently no PR" and clears `pr_url` / `pr_number` / `pr_state` / `pr_merge_readiness`. Catch-and-continue alone would therefore wipe a manually pasted PR link the moment the owning connector's CLI was missing.

Each `resolve_pr_*` call reads the repo's remotes once (`crates/main/git/worktrees/src/git/git_remotes.rs`, cached, and it never rejects), then:

1. Remotes unreadable, or no connector claims them, and the call **fails** with `PrError::Unavailable`. Degraded, never a clean miss.
2. Ownership is narrowed to the **primary** remote (`origin` first), falling back to the full list when nothing claims the primary. With an Azure `origin` and a GitHub `upstream` both connectors would otherwise claim, array order would decide, and `resolve_pr_by_number()` could return upstream's PR 42 - a mislink, which is worse than a miss.

   That fallback is itself a guess, so `resolve_by_number` is refused it entirely: if the primary remote belongs to an unregistered host, a claimed `upstream` is not evidence that THIS repo's PRs live there. The inferred tiers can take the guess because `disambiguate` guards them (branch hint, fork drop, base match); the number tier bypasses every guard by design, because an explicit number is unambiguous WITHIN one repo. So a repo whose primary remote no connector claims resolves by branch and commit, but never by number.
3. An owner that implements no resolver of that kind **fails**: nothing ran, so "there is no PR" was never established.
4. Owning connectors run in order. A degrade error is remembered and the next owner still gets its turn; any other exception propagates unchanged, since an unknown error is not the registry's to classify or swallow.
5. All owners ran cleanly and matched nothing, and only then is none returned.
6. Otherwise the remembered error is rethrown **unchanged**. Rethrowing the original instance is load-bearing: `linking.rs` recognizes a degrade by the kind of the error, and a wrapped copy would fall into the generic error branch, leave the degraded status unset, and arm the very link wipe this machinery prevents. The first *transient* outranks the first *unavailable*, because a transient proves a real owning connector reached the network.

`matches_pr_command` and `detect_pr` are deliberately NOT gated: they take no cwd, `detect_pr` is the degradation fallback used precisely when the remotes may be unreadable, and it only ever ADDS a link. Connectors' URL patterns are host-specific and disjoint, so first-match is unambiguous.

Being required is not the same as being safe: a connector can still write a `matches_remote` that always answers true, and it compiles. What holds the invariant is the failure in step 1 and the tier deferral in the ladder. `crates/main/pr/src/registry/tests.rs` holds the dispatch rules.

## Connector Status

| Provider | Status | CLI dependency | Notes |
|----------|--------|----------------|-------|
| GitHub | stable | `gh` | PRs via `gh pr` / `gh api` (the commit tier's REST commit-pulls, the required-checks GraphQL read, and, behind `git.prBypassCountsAsReady`, the merge-bypass GraphQL probe and the ruleset REST reads), reusing the board importer's `gh` client. |
| Azure DevOps | stable | `az` + the `azure-devops` extension | PRs via `az repos pr` plus two `az rest` calls (the commit tier's `pullrequestquery`, and the branch-policy evaluations for a PR whose preview merge succeeded), reusing the board importer's `az` client. The commit tier sees completed PRs only (see [Azure DevOps connector](azure-devops.md)). |
| GitLab | stable | none: the sign-in saved in Backlog > Import Tasks | Merge requests over REST through the GitLab board client, on gitlab.com and self-managed GitLab, never `glab`. The sign-in asks for the `api` scope; a read-only one imports but cannot create (see [GitLab connector](gitlab.md)). |
| Bitbucket | stable | none: the sign-in saved in Backlog > Import Tasks | Pull requests over REST through the Bitbucket board client, on Bitbucket Cloud and Data Center. Pipelines step logs on Cloud only; Data Center's build logs live on the CI server (see [Bitbucket connector](bitbucket.md)). |

Adding a provider means implementing `PrConnector` under `adapters/<provider>/`, adding it to `Platforms` and appending it in `PullRequestRegistry::new`.

That used to come with "no changes to the platform-agnostic registry API or its callers", which the Azure DevOps connector disproved: the dispatch loops caught no error, so the first connector whose CLI was missing failed and aborted before any later connector ran, and registering a second adapter changed nothing until the dispatch layer grew the ownership gate. A third provider does now drop in cleanly - but implement `matches_remote` honestly, and make the connector's own resolvers return none rather than fail on a remote it does not own.

## See Also

- [Board Integration](../boards.md) - the analogous adapter system for importing board issues.
- [Agents](../agents/index.md) - the adapter system for AI coding agents that both patterns mirror.
- [System overview](../../architecture/system-overview.md) - the `task:resolvePr` message and task schema in the main architecture doc.
