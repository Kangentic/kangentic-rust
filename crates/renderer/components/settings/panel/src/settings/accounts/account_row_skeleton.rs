use dioxus::prelude::*;

use super::account_row_layout::{
    ACCOUNT_ROW_TOP_LINE_CLASS, ACCOUNT_USAGE_GRID_CLASS, ACCOUNT_USAGE_PERCENT_CELL_CLASS,
    ACCOUNT_USAGE_RESET_CELL_CLASS,
};
use crate::app::use_stats_accounts_app;
use crate::settings::settings_card::{CardTile, SKELETON_BAR_CLASS};

#[component]
fn SkeletonUsageLine() -> Element {
    let app = use_stats_accounts_app();
    rsx! {
        span { class: "flex h-4 items-center gap-1.5",
            span { class: "h-[11px] w-[11px] rounded-full bg-fg/[0.08]" }
            span { class: "h-3 w-[60px] {SKELETON_BAR_CLASS}" }
        }
        span { class: "flex h-4 min-w-0 items-center gap-1.5",
            {app.open.rate_limit_track(None, 0.0, "min-w-[40px] flex-1")}
            span { class: "flex justify-end {ACCOUNT_USAGE_PERCENT_CELL_CLASS}",
                span { class: "h-3 w-6 {SKELETON_BAR_CLASS}" }
            }
        }
        span { class: "h-4 gap-1.5 {ACCOUNT_USAGE_RESET_CELL_CLASS}",
            span { class: "h-[11px] w-[11px] rounded-full bg-fg/[0.08]" }
            span { class: "h-3 w-12 {SKELETON_BAR_CLASS}" }
        }
    }
}

/// The place of an account's row before anything is known, as high as the row will be.
#[component]
pub fn AccountRowSkeleton() -> Element {
    rsx! {
        CardTile { class: "flex flex-col", test_id: "account-row-skeleton",
            div { class: ACCOUNT_ROW_TOP_LINE_CLASS, aria_hidden: "true",
                span { class: "h-3 w-[118px] {SKELETON_BAR_CLASS}" }
                span { class: "h-[18px] w-[34px] flex-shrink-0 rounded border border-edge" }
            }
            div { class: ACCOUNT_USAGE_GRID_CLASS, aria_hidden: "true",
                SkeletonUsageLine {}
                SkeletonUsageLine {}
            }
        }
    }
}
