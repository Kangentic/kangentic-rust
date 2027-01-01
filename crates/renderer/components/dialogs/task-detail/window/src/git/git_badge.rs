//! The mark on a Changes button, and what its tooltip says: `git-badge.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::git::{GitWorkBadge, git_work_badge, pushable_commit_count};
use kangentic_shared_types::GitWorkState;
use kangentic_ui_common::badges::icon_badge::{IconBadge, IconBadgeKind, IconBadgePlacement};
use kangentic_ui_common::overlays::tooltip::TooltipRow;

#[must_use]
pub fn changes_badge_kind(
    pr_fix_count: usize,
    pr_ready: bool,
    state: Option<&GitWorkState>,
) -> Option<IconBadgeKind> {
    git_work_badge(pr_fix_count, pr_ready, state).map(|badge| match badge {
        GitWorkBadge::PrProblems => IconBadgeKind::Problems,
        GitWorkBadge::Uncommitted => IconBadgeKind::Uncommitted,
        GitWorkBadge::Unpushed => IconBadgeKind::Unpushed,
        GitWorkBadge::PrReady => IconBadgeKind::Ready,
    })
}

fn fact(id: &str, kind: IconBadgeKind, label: String) -> TooltipRow {
    TooltipRow {
        label,
        keys: Vec::new(),
        icon: Some(rsx! {
            IconBadge { kind, placement: IconBadgePlacement::Tip }
        }),
        id: Some(id.to_owned()),
    }
}

/// Everything that is so, where the mark says only the first.
#[must_use]
pub fn changes_facts(
    pr_fix_count: usize,
    pr_ready: bool,
    state: Option<&GitWorkState>,
) -> Vec<TooltipRow> {
    let mut facts = Vec::new();
    if pr_fix_count > 0 {
        let label = t!(
            "{prFixCount, plural, one {# problem on the PR} other {# problems on the PR}}",
            prFixCount = pr_fix_count
        );
        facts.push(fact("pr-problems", IconBadgeKind::Problems, label));
    } else if pr_ready {
        facts.push(fact(
            "pr-ready",
            IconBadgeKind::Ready,
            t!("Pull request ready"),
        ));
    }
    let file_count = state.map_or(0.0, |state| state.uncommitted_file_count.get());
    if file_count > 0.0 {
        let label = t!(
            "{fileCount, plural, one {# uncommitted file} other {# uncommitted files}}",
            fileCount = file_count
        );
        facts.push(fact("uncommitted", IconBadgeKind::Uncommitted, label));
    }
    let commit_count = state.map_or(0.0, pushable_commit_count);
    if commit_count > 0.0 {
        let label = t!(
            "{commitCount, plural, one {# commit not pushed} other {# commits not pushed}}",
            commitCount = commit_count
        );
        facts.push(fact("unpushed", IconBadgeKind::Unpushed, label));
    }
    facts
}
