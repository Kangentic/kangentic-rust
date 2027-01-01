//! What each tool of a session did, over the count of its calls.

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_types::{Number, PerToolStat};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PopoverVertical, use_popover_position,
};
use kangentic_ui_common::page::{ElementRef, use_element_ref, use_escape, use_outside_press};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::WRENCH;
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use kangentic_window_api::messages::sessions::{GetToolBreakdown, GetToolResultTokens};

use crate::context_bar::by_tool_table::ByToolTable;
use crate::terminals_page::use_terminals_page;

#[derive(Debug, Clone, PartialEq)]
pub enum ToolBreakdownSource {
    /// Asks for the tools of a session, and again whenever `refresh_signal` changes.
    Session {
        session_id: String,
        refresh_signal: Number,
    },
    /// Shows these.
    Rows(Vec<PerToolStat>),
}

#[derive(Debug, Clone, PartialEq)]
struct ResultTokens {
    session_id: String,
    by_tool: IndexMap<String, Number>,
}

#[component]
pub fn ToolBreakdownPopover(
    trigger: ElementRef,
    source: ToolBreakdownSource,
    #[props(default = PopoverVertical::Above)] placement: PopoverVertical,
    onclose: EventHandler<()>,
    test_id: Option<String>,
) -> Element {
    let page = use_terminals_page();
    let popover = use_element_ref();
    // The rows of the last session stay until those of the next one are there.
    let mut fetched_rows = use_signal(Vec::<PerToolStat>::new);
    let mut result_tokens = use_signal(|| None::<ResultTokens>);
    let options = PopoverOptions {
        prefer_vertical: placement,
        ..PopoverOptions::FIXED
    };
    let origin = use_popover_position(&trigger, &popover, true, options).corner_origin();
    let outside = use_outside();
    let is_placed = use_hook(|| CopyValue::new(false));
    use_effect_on(trigger.clone(), {
        let popover = popover.clone();
        move |trigger: &ElementRef| {
            // The hook above placed it the first time, and does not hear of another trigger.
            let mut is_placed = is_placed;
            if is_placed.replace(true)
                && let Some((trigger, popover)) = trigger.get().zip(popover.get())
            {
                outside.place_popover(&trigger, &popover, options);
            }
        }
    });

    let asked = match &source {
        ToolBreakdownSource::Session {
            session_id,
            refresh_signal,
        } => Some((session_id.clone(), *refresh_signal)),
        ToolBreakdownSource::Rows(_) => None,
    };
    use_effect_on(asked.clone(), move |asked: &Option<(String, Number)>| {
        let (session_id, _) = asked.clone()?;
        let life = Life::default();
        let screens = Screens::here();
        // An answer that does not come leaves what shows, as in the original.
        let rows = page.ask(GetToolBreakdown {
            session_id: session_id.clone(),
        });
        screens.spawn({
            let life = life.clone();
            async move {
                if let Ok(rows) = rows.await
                    && !life.is_over()
                {
                    fetched_rows.set(rows);
                }
            }
        });
        let tokens = page.ask(GetToolResultTokens {
            session_id: session_id.clone(),
        });
        screens.spawn({
            let life = life.clone();
            async move {
                if let Ok(Some(by_tool)) = tokens.await
                    && !life.is_over()
                {
                    result_tokens.set(Some(ResultTokens {
                        session_id,
                        by_tool,
                    }));
                }
            }
        });
        Some(life.end_on_drop())
    });

    use_outside_press(true, [&popover, &trigger], move || onclose.call(()));
    use_escape(true, move |event| {
        event.stop_propagation();
        onclose.call(());
    });

    let rows = match source {
        ToolBreakdownSource::Rows(rows) => rows,
        ToolBreakdownSource::Session { .. } => fetched_rows(),
    };
    let tokens = result_tokens.read();
    let tokens = tokens.as_ref().filter(|tokens| {
        asked
            .as_ref()
            .is_some_and(|(session_id, _)| *session_id == tokens.session_id)
    });
    let rows = with_result_tokens(rows, tokens.map(|tokens| &tokens.by_tool));
    rsx! {
        OverlayPopover {
            open: true,
            popover,
            portal: true,
            transform_origin: origin,
            class: "fixed z-[2147483646] bg-surface-raised border border-edge rounded-lg shadow-xl w-max max-w-[min(480px,var(--popover-available-width,480px))] max-h-[min(340px,var(--popover-available-height,340px))] overflow-y-auto",
            "data-testid": test_id,
            div { class: "px-3 pt-2 pb-1 text-[11px] font-semibold uppercase tracking-wider text-fg-faint flex items-center gap-1.5",
                Icon { icon: WRENCH, size: 11.0 }
                {t!("Tool calls")}
            }
            if rows.is_empty() {
                div { class: "px-3 py-3 text-xs text-fg-disabled whitespace-nowrap", {t!("No tool calls yet")} }
            } else {
                ByToolTable { rows }
            }
        }
    }
}

/// Puts the tokens of each tool's output beside what else is known of it.
#[must_use]
fn with_result_tokens(
    rows: Vec<PerToolStat>,
    by_tool: Option<&IndexMap<String, Number>>,
) -> Vec<PerToolStat> {
    let Some(by_tool) = by_tool else {
        return rows;
    };
    let with_tokens = |row: PerToolStat| PerToolStat {
        result_tokens: by_tool.get(&row.tool_name).copied().or(row.result_tokens),
        ..row
    };
    rows.into_iter().map(with_tokens).collect()
}
