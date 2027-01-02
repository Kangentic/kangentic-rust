---
type: Reference
title: Worktree test coverage
description: Which Rust tests cover worktree creation, setup, spare worktrees, removal and the deferred delete, the git queue, base branch resolution, the fetch scheduler, folder trust, hooks, the session queue and process reaping.
tags: [worktrees, tests, unit]
sources:
  - resource: crates/main/git/worktrees/src/worktree_manager/tests.rs
  - resource: crates/main/git/worktrees/src/create/spare_worktree/tests.rs
  - resource: crates/main/git/worktrees/src/removal/worktree_removal/tests.rs
  - resource: crates/main/git/worktrees/src/removal/removed_worktrees.rs
  - resource: crates/main/git/worktrees/src/removal/removed_worktrees/refused_tests.rs
  - resource: crates/main/git/worktrees/src/removal/removed_worktrees/real_rules_tests.rs
  - resource: crates/main/git/worktrees/src/git/git_queue.rs
  - resource: crates/main/git/worktrees/src/git/git_fetch_scheduler.rs
  - resource: crates/main/git/core/src/history/base_branch.rs
  - resource: crates/main/git/core/src/process/fetch_throttle.rs
  - resource: crates/main/git/core/src/process/spawn_with_abort.rs
  - resource: crates/main/git/core/src/process/zombie_reaper/tests.rs
  - resource: crates/main/agent/adapters/claude/sessions/tests/recordings/claude_files.rs
  - resource: crates/main/agent/adapters/claude/adapter/tests/recordings/hooks.rs
  - resource: crates/main/pty/sessions/src/recordings/rows.rs
  - resource: crates/main/pty/output/tests/reaper_queue.rs
  - resource: crates/main/pty/output/tests/recordings/process_tag.rs
  - resource: crates/main/pty/host/src/core/tests/reaps.rs
  - resource: crates/main/pty/host/src/core/tests/roots.rs
---
# Worktree test coverage

The Rust tests below cover the areas of the worktree strategy. Each name is a test function in the
file the section names. Many files under a `recordings` folder play what 0.74.0 did and compare the
answers. A test marked `#[ignore = "needs the VM"]` runs in the test container only.

## Folder trust (`claude_files.rs`)

In `crates/main/agent/adapters/claude/sessions/tests/recordings/`:

- `trusts_a_folder`, `trusts_where_links_lead_to`, `trusts_a_folder_on_a_host`
- `loses_no_entry_when_starts_come_together`, `writes_nothing_without_the_lock`
- `waits_for_a_file_that_is_held`, `keeps_the_only_whole_copy`, `leaves_a_file_it_cannot_read`
- `keeps_the_entry_of_a_worktree_that_came_back`, `takes_claudes_data_along_when_a_project_moves`
- `a_preview_changes_its_own_folders_only`

## Worktree creation

In `crates/main/git/worktrees/src/worktree_manager/tests.rs`.

**Base and fetch:**

- `makes_a_worktree_on_a_branch_named_after_the_task`, `each_worktree_keeps_its_own_base`
- `takes_the_base_the_repository_has`, `cuts_from_a_tag_or_a_commit_as_it_is`
- `cuts_from_origin_unless_the_local_base_is_ahead`, `sees_what_a_fetch_brought`
- `checks_out_while_origin_is_asked_and_moves_to_what_it_brings`,
  `goes_to_the_branch_here_when_origin_fell_behind_it`
- `a_fetch_that_fails_leaves_the_start_that_was_checked_before`
- `a_checkout_that_cannot_note_its_base_goes_on`, `a_repository_without_settings_for_a_worktree_keeps_the_base_itself`
- `a_fetch_that_brings_no_branch_of_origin_leaves_the_start_that_was_checked`

**Sparse-checkout:** `leaves_the_commands_out_in_the_words_this_git_knows`.

**Setup, copies and links:**

- `copies_then_links_then_runs_the_script`, `links_the_folders_of_the_setup_and_copies_none_of_them`
- `a_script_that_fails_fails_the_setup_and_says_how_it_ended`
- `an_abort_ends_the_setup_where_it_is`, `an_abort_ends_a_creation_before_git_makes_anything`
- `tells_every_half_minute_that_the_script_runs_until_it_is_called_off`
- `as_many_checkout_workers_as_the_computer_has_and_the_user_wins`
- `copy_entries.rs`: `copies_what_a_glob_matches_and_nothing_else`, `never_writes_through_a_link_of_the_worktree`,
  `never_follows_a_link_of_the_project`, `a_list_over_a_limit_copies_nothing`, `copies_again_only_what_changed`
- `worktree_copy_client.rs`: `copies_in_a_worker_and_ends_it_on_the_answer`, `the_app_copies_itself_when_no_worker_can`
- `worktree_links.rs`: `shares_a_folder_that_git_never_sees`, `takes_every_link_out_and_only_links`,
  `refuses_while_a_link_stays`
- `crates/main/git/core/src/process/spawn_with_abort.rs`: `ends_a_script_with_all_it_started_and_waits_for_that`,
  `stops_waiting_for_a_script_that_does_not_end`, `ends_what_a_script_left_when_its_host_is_lost`

**Leftovers and branches:**

- `a_worktree_whose_folder_went_comes_back_with_its_commits`, `a_branch_left_behind_counts_as_new_until_it_has_a_commit`
- `clears_its_own_leftover_while_it_holds_the_path`, `a_folder_marked_for_another_task_is_never_cleared`
- `an_empty_folder_that_stays_is_used`, `says_what_keeps_a_folder_that_is_in_the_way`
- `renames_a_branch_after_its_title`, `removes_a_branch_and_with_care_only_one_that_loses_nothing`
- `lists_the_worktrees_and_finds_the_one_with_a_branch`
- `worktree_porcelain.rs`: `reads_the_list_the_same`
- `worktree_list.rs`: `a_worktree_whose_folder_is_gone_keeps_its_branch_and_costs_the_others_nothing`,
  `a_project_whose_folder_is_gone_or_that_has_no_git_lists_nothing`
- `worktree_creation_registry.rs`: `a_hold_keeps_others_off_until_it_goes`, `stops_the_script_of_a_path`
- `run_init_script.rs`: `counts_one_for_as_long_as_it_runs`

**A failing `post-checkout` hook** (`worktree_add.rs`): `a_hook_that_fails_leaves_the_worktree_as_made`,
`a_checkout_that_has_to_be_clean_fails_when_the_hook_changed_a_file`,
`a_worktree_git_does_not_know_or_that_is_locked_is_only_a_part`.

`crates/main/ipc/task-lifecycle/src/tests/task_git.rs` plays how a task gets its worktree and branch
(`replays_how_a_task_gets_its_worktree_and_branch`).

## Spare worktrees (`spare_worktree/tests.rs`)

- `a_task_takes_the_spare_where_it_is`, `without_a_script_the_spare_moves_to_the_folder_of_the_task`,
  `a_spare_that_git_does_not_move_stays_and_is_the_tasks`
- `a_claim_takes_the_newest_that_nobody_has`, `a_claim_that_fails_leaves_nothing_of_the_spare`
- `a_spare_takes_the_branch_while_origin_is_asked_and_moves_to_what_it_brings`
- `a_fetch_that_lands_in_the_checkout_of_a_claim_is_not_undone_by_its_files`,
  `a_fetch_that_lands_in_the_checkout_does_not_hide_what_is_in_the_way`
- `a_sweep_discards_what_is_half_made_or_stale`, `makes_one_spare_for_every_request`
- `a_script_that_fails_leaves_no_spare_and_is_tried_again_only_when_asked`
- `stops_making_spares_for_a_script_that_takes_half_as_long_again`
- `a_build_stops_for_the_script_of_a_task_and_starts_again`, `a_stop_waits_for_the_claim_that_has_a_spare`
- `a_record_that_is_not_whole_is_none`, `a_spare_that_stays_frees_its_branch`,
  `a_claim_that_is_called_off_during_the_fetch_leaves_the_spare_for_the_next`

**A path git still has registered** (`worktree_manager/tests.rs`, on a real git):

- `a_path_that_git_still_has_registered_is_cleared_and_the_branch_keeps_its_commits`,
  `a_new_branch_on_a_registered_path_still_says_where_it_was_cut`, `a_first_creation_prunes_nothing`
- `a_worktree_that_somebody_locked_stays_and_the_start_fails_with_the_words_of_git`,
  `a_prune_that_fails_after_a_refused_add_leaves_the_refusal_of_the_add`

`task_git.rs` in `ipc/lifecycle` adds `a_project_without_a_script_takes_a_spare_too`.

## Removal

In `crates/main/git/worktrees/src/removal/worktree_removal/tests.rs`:

- `only_a_folder_right_below_the_worktrees_is_ever_removed`, `neither_way_to_remove_touches_anything_but_a_worktree`
- `git_removes_a_worktree_and_what_its_links_name_stays`, `what_git_refuses_is_removed_by_hand_and_pruned`,
  `a_prune_that_fails_after_the_folder_is_gone_leaves_a_removal_that_worked`, `without_a_git_the_folder_still_goes`
- `a_path_a_creation_holds_is_only_the_holders_to_remove`, `a_removal_stops_the_setup_and_waits_for_the_creation`
- `a_folder_that_is_held_costs_no_more_than_its_profile_allows`, `node_modules_gets_at_most_ten_seconds_of_the_thirty`
- `git_is_never_asked_while_windows_will_not_say_what_node_modules_is`, and in `node_modules_link.rs`
  `what_windows_will_not_identify_stays_and_may_be_a_link`
- `tries_once_more_when_a_reap_ended_something`, `the_listeners_hear_of_a_removal_and_cannot_stop_it`

**The move aside and the deferred delete** (same file and `removed_worktrees.rs`):

- `a_worktree_moves_aside_without_its_links_and_git_forgets_it`,
  `a_move_that_fails_changes_nothing_and_one_of_nothing_still_prunes`
- `deletes_every_copy_in_the_background`, `waits_while_a_script_runs_and_stops_when_told`,
  `ends_between_two_batches_when_the_app_closes`
- `only_what_lies_in_the_folder_may_be_deleted`, `never_enters_what_may_be_a_link`
- `a_denied_folder_stays_alone_and_is_named`, and on a folder whose rights `icacls` took away
  `a_folder_windows_really_denies_stays_alone_with_its_rights`
- `a_folder_that_will_not_go_keeps_no_later_one`, `names_what_is_refused_before_what_is_held`,
  `a_held_file_gets_one_try_after_three_that_used_up_theirs`
- `a_panic_in_one_copy_ends_the_delete_of_no_other`, `a_panic_in_one_copy_of_a_project_that_goes_keeps_no_other`,
  `a_stop_after_a_failure_is_still_a_stop`
- `tries_a_folder_again_that_is_held_for_a_moment`, `clears_the_mark_of_a_read_only_file`

**A copy that access is refused to** (`removed_worktrees/refused_tests.rs`):

- `tells_of_a_refused_copy_once_after_a_second_look`, `the_wait_starts_over_for_another_entry`,
  `says_nothing_when_the_refusal_ends_before_the_second_look`,
  `says_nothing_of_a_copy_that_is_held_or_failed_otherwise_or_is_old`
- `a_stop_calls_the_second_look_off`, `no_second_look_comes_while_the_app_ends`,
  `tells_of_a_second_copy_that_is_refused_while_the_first_one_waits`
- With the command of macOS faked, `clears_the_access_rules_of_what_is_left_once_and_the_copy_goes`,
  `tells_once_of_a_folder_that_stays_though_the_rules_were_cleared_or_would_not_go` and
  `runs_nothing_on_another_system_or_for_another_refusal`
- On a Mac alone, with real rules (`real_rules_tests.rs`),
  `a_rule_refuses_the_delete_whatever_the_mode_of_the_folder_around_it`,
  `a_copy_full_of_rules_goes_and_what_a_link_points_at_keeps_its_own` and
  `a_file_with_a_second_name_outside_keeps_its_rule`. A pull request only compiles there. The nightly run plays them

`crates/main/transition-engine/engine/tests/recordings/cleanup.rs` covers the clean-up at a project
open (`worktrees_of_finished_tasks_are_removed_again`, `orphaned_worktrees_are_told_apart`,
`tasks_in_to_do_are_reset`). `pruning.rs` beside it has which folders the sweep takes, and `worktrees.rs` plays it on
a real git: a worktree somebody made by hand stays with its uncommitted file
(`a_worktree_that_somebody_made_by_hand_stays_with_its_work`), and so do one nested in a folder, another repository's
checkout and the worktree of a project that moved. A leftover with a name Kangentic makes is set aside though git lists
it (`a_leftover_with_a_name_of_ours_goes_though_git_lists_it`).

`crates/main/ipc/task-lifecycle/src/tests/task_cleanup.rs` plays the end of a task, the removal of its worktree
included (`replays_the_end_of_a_task`).

What kept an entry on the disk is told apart in `removal_block.rs`. A project delete on a real folder is in
`crates/main/ipc/task-lifecycle/src/tests/real_git.rs`: with one denied entry only that entry and its parents stay
(`a_denied_folder_of_a_removed_project_keeps_nothing_beside_it`), and a held `.kangentic/` is left empty
(`a_held_folder_of_a_removed_project_is_left_empty`). A link that is still inside goes as a link
(`a_link_left_in_a_removed_project_is_not_gone_through`).

## Git queue (`git_queue.rs`)

- `runs_one_job_at_a_time_in_a_project_and_projects_side_by_side`
- `a_job_of_the_users_passes_the_ones_in_the_background_and_equals_keep_their_order`
- `goes_on_after_a_job_that_fails_and_one_whose_caller_left`
- `a_closed_project_calls_off_what_waits_and_starts_again`
- `prunes_once_in_ten_minutes_and_after_what_the_user_asked_for`

## Base branch resolution

In `crates/main/git/core/src/history/base_branch.rs`: `tries_only_the_tasks_own_base_or_else_the_usual_names`,
`fetches_a_base_that_only_origin_has`, `asks_for_a_tag_only_when_origin_answered`,
`says_what_was_tried`.

## Background remote refresh

- `git_fetch_scheduler.rs`: `sweeps_at_once_and_every_five_minutes_after`, `with_the_switch_off_it_sweeps_once`,
  `a_stop_ends_only_the_project_it_names`,
  `another_project_takes_over_and_one_that_is_not_current_is_skipped`
- `fetch_throttle.rs` (in `git/core`): `fetches_a_branch_once_in_thirty_seconds`,
  `never_asks_for_a_password_when_told_not_to`, `worktrees_of_one_repository_share_a_fetch`

## Hooks (`hooks.rs`)

In `crates/main/agent/adapters/claude/adapter/tests/recordings/`: `gives_a_session_its_hooks`,
`takes_its_hooks_out_of_a_folder`, `says_when_a_folder_has_a_broken_hook`.

## Session queue

In `crates/main/pty/sessions/src/recordings/rows.rs`: `starts_wait_in_line_as_in_the_original`,
`nothing_starts_while_the_app_quits`.

## Process reaping

- `crates/main/git/core/src/process/zombie_reaper/tests.rs`, the scan before a removal:
  `picks_the_processes_the_original_picks`, `sweeps_nothing_without_a_whole_picture`,
  `spares_itself_and_its_parents_in_a_worktree`, `keeps_a_scan_for_five_seconds_and_never_an_empty_one`
- `crates/main/pty/output/tests/recordings/process_tag.rs`, the plan of a task's reap:
  `plans_the_reaps_the_original_plans`, `reads_and_writes_the_tag_as_the_original_does`,
  `pairs_the_connections_the_original_pairs`
- The same folder: `reaps.rs` (the passes), `linux.rs`, `darwin.rs`, `windows.rs` and `wsl.rs` (each
  platform's reader, all of them run on every system)
- `crates/main/pty/output/tests/reaper_queue.rs`: `requests_that_come_in_during_a_reap_are_done_together`,
  `a_request_that_only_asks_never_joins_one_that_kills`, `stops_run_one_at_a_time`
- `crates/main/pty/host/src/core/tests/reaps.rs`: `an_open_terminal_and_what_it_runs_are_never_reaped`,
  `a_computer_whose_processes_cannot_be_read_ends_nothing`
- `crates/main/pty/host/src/core/tests/roots.rs`: `after_the_grace_only_what_the_shell_itself_started_is_ended`,
  `after_a_kill_the_agent_of_the_shell_is_waited_for`
