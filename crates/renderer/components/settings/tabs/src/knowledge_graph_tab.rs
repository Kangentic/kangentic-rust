//! The local model, the agent that answers from the index, and what the index holds: `KnowledgeGraphTab.tsx`.

pub mod index_sources;

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_content::retrieval::answer_agent::{
    AgentJob, agent_job_choice, answer_setup_gap, task_summaries_on,
};
use kangentic_shared_content::retrieval::embedding_models::{
    EMBEDDING_MODELS, resolve_embedding_model,
};
use kangentic_shared_content::retrieval::task_summaries::SUMMARY_BATCH_SIZE;
use kangentic_shared_domain::dictation::license_links;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfig, KnowledgeGraphAcceleration, KnowledgeGraphModelState,
    KnowledgeGraphModelStatus, KnowledgeGraphSemanticState, KnowledgeGraphStatus, Number,
};
use kangentic_ui_common::asking::{Show as _, ask, go_on, use_life};
use kangentic_ui_common::controls::segmented_control::SegmentedControlOption;
use kangentic_ui_common::dialogs::confirm_dialog::ConfirmDialog;
use kangentic_ui_common::fields::setting_text::{SETTING_DESCRIPTION_CLASS, SETTING_LABEL_CLASS};
use kangentic_ui_common::messages::open_external;
use kangentic_ui_hooks::knowledge_graph_support::knowledge_graph_unavailable_tag;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::icon::{BRAIN, DATABASE, ROTATE_CCW};
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardChoiceRow, CardLink, CardLinkRow, CardSource, CardSourceList, CardSourceToggle,
    CardStatusRow, CardStatusTone, CardTile, SettingsCard,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_window_api::messages::knowledge_graph::{GetStatus, RebuildIndex, RebuildPlan};

use crate::app::use_settings_tabs_app;
use crate::fields::answer_agent_rows::{
    AnswerAgentChoice, AnswerAgentPatch, AnswerAgentRows, AnswerAgentSettings,
};
use crate::fields::tile::{change, choice, glyph, ids, saves, tile};
use crate::knowledge_graph_tab::index_sources::{
    SourceRequirementInput, SourceRequirements, always_on_line, code_info, code_line,
    source_requirements, summaries_info, summaries_line,
};
use crate::toast::failure_toast;
use crate::wait::{Every, after};

const POLL_MS: i32 = 1500;

fn semantic_platform_note(status: &KnowledgeGraphStatus) -> Option<String> {
    let said = |error: &Option<String>| error.clone().filter(|error| !error.is_empty());
    match status.semantic {
        KnowledgeGraphSemanticState::Lexical => Some(match said(&status.vec_error) {
            Some(error) => t!(
                "Vector search is unavailable - showing keyword matches. ({vecError})",
                vecError = error
            ),
            None => t!("Vector search is unavailable on this platform - showing keyword matches."),
        }),
        KnowledgeGraphSemanticState::Error => {
            let could_not_load = status.worker_load_failed == Some(true);
            Some(match said(&status.worker_error) {
                Some(error) if could_not_load => t!(
                    "The local model could not load on this computer - showing keyword matches until Kangentic restarts. ({workerError})",
                    workerError = error
                ),
                None if could_not_load => t!(
                    "The local model could not load on this computer - showing keyword matches until Kangentic restarts."
                ),
                Some(error) => t!(
                    "The local model is unavailable - showing keyword matches. ({workerError})",
                    workerError = error
                ),
                None => t!("The local model is unavailable - showing keyword matches."),
            })
        }
        KnowledgeGraphSemanticState::Disabled
        | KnowledgeGraphSemanticState::Downloading
        | KnowledgeGraphSemanticState::Hybrid => None,
    }
}

fn option_with_id<Of>(
    value: impl Into<Of>,
    label: String,
    test_id: String,
) -> SegmentedControlOption<Of> {
    SegmentedControlOption {
        test_id: Some(test_id),
        ..choice(value, label, None)
    }
}

/// The status, asked for again and again while the index is on.
fn use_polled_status(
    indexing_enabled: bool,
    semantic_enabled: bool,
) -> Option<Shared<KnowledgeGraphStatus>> {
    let core = use_core();
    let mut status = use_signal(|| None::<Shared<KnowledgeGraphStatus>>);
    use_effect_on(
        (indexing_enabled, semantic_enabled),
        move |(indexing_enabled, _)| {
            if !indexing_enabled {
                // Switched on again, it starts from nothing.
                status.set(None);
                return None;
            }
            let life = Life::default();
            let is_polling = Rc::new(Cell::new(false));
            let ends = life.clone().end_on_drop();
            let poll = move || {
                if is_polling.replace(true) {
                    return;
                }
                let (core, life, is_polling) = (core.clone(), life.clone(), Rc::clone(&is_polling));
                drop(go_on(async move {
                    let answer = ask(&core, GetStatus {}).await;
                    if let Ok(next) = answer
                        && !life.is_over()
                    {
                        status.show(Some(next.into()));
                    }
                    is_polling.set(false);
                }));
            };
            poll();
            Some((ends, Every::new(POLL_MS, poll)))
        },
    );
    status().filter(|_| indexing_enabled)
}

#[component]
pub fn KnowledgeGraphTab(global_config: Shared<AppConfig>) -> Element {
    let core = use_core();
    let app = use_stats_accounts_app();
    let update_global = use_scoped_update(SettingScope::Global);
    let computer = use_settings_tabs_app().computer.clone();
    let config = global_config.knowledge_graph.as_ref();
    let indexing_enabled = config
        .and_then(|config| config.indexing_enabled)
        .unwrap_or(true);
    let supported = computer.knowledge_graph_supported();
    let semantic_enabled = computer.knowledge_graph_on(config);
    let embedding_model =
        resolve_embedding_model(config.and_then(|config| config.local_model.as_deref()));
    let acceleration = config.and_then(|config| config.acceleration.clone());
    let acceleration = acceleration.unwrap_or_else(|| KnowledgeGraphAcceleration::Auto.into());
    let agents = use_store(app.configs.store(), |state| state.agent_list.clone());
    let answers = |agent: &&AgentDetectionInfo| {
        agent.found && agent.supports_answer_from_context == Some(true)
    };
    let capable_agents: Vec<_> = agents.iter().filter(answers).cloned().collect();
    let summaries_on = task_summaries_on(config);
    let code_on = config.and_then(|config| config.source_code) != Some(false);
    let agent_choice = agent_job_choice(config, AgentJob::Answer);
    let status = use_polled_status(indexing_enabled, semantic_enabled);
    let status = status.as_deref();

    let life = use_life();
    let rebuilding = use_signal(|| false);
    let mut planning = use_signal(|| false);
    let mut rebuild_ask = use_signal(|| None::<Number>);
    let run_rebuild = {
        let (core, app, life) = (core.clone(), app.clone(), life.clone());
        move || {
            rebuild_ask.show(None);
            rebuilding.show(true);
            let (core, app, life) = (core.clone(), app.clone(), life.clone());
            drop(go_on(async move {
                if let Err(error) = ask(&core, RebuildIndex {}).await {
                    let title = t!("Couldn't rebuild the index");
                    app.toasts.add_toast(failure_toast(title, &error));
                }
                after(1200).await;
                if !life.is_over() {
                    rebuilding.show(false);
                }
            }));
        }
    };
    let ask_to_rebuild = {
        let (core, app, run_rebuild) = (core.clone(), app.clone(), run_rebuild.clone());
        move |_| {
            planning.set(true);
            let (core, app, life, run_rebuild) =
                (core.clone(), app.clone(), life.clone(), run_rebuild.clone());
            drop(go_on(async move {
                match ask(&core, RebuildPlan {}).await {
                    Ok(plan) if plan.summaries_to_rewrite > 0.0 => {
                        if !life.is_over() {
                            rebuild_ask.show(Some(plan.summaries_to_rewrite));
                        }
                    }
                    Ok(_) => run_rebuild(),
                    Err(error) => {
                        let error: CaughtError = error;
                        app.toasts
                            .add_toast(failure_toast(t!("Rebuild didn't start"), &error));
                    }
                }
                if !life.is_over() {
                    planning.show(false);
                }
            }));
        }
    };

    let needs = source_requirements(SourceRequirementInput {
        knowledge_graph_supported: supported,
        semantic_enabled,
        answer_capable_agents: capable_agents.len(),
        agent_setup: answer_setup_gap(&agents, agent_choice.agent, agent_choice.model, true),
        agent_chosen: agent_choice.agent.is_some_and(|agent| !agent.is_empty()),
    });
    let is_ready = indexing_enabled && semantic_enabled;
    let model = status
        .and_then(|status| status.model.clone())
        .filter(|_| semantic_enabled);
    let active_backend = status.and_then(|status| status.active_backend.clone());
    let platform_note = status.and_then(semantic_platform_note);
    let links = license_links(&[embedding_model.license]).into_iter();
    let links: Vec<_> = links
        .map(|license| CardLink {
            label: license.name.to_owned(),
            href: license.url.to_owned(),
        })
        .collect();
    let no_agent = capable_agents.is_empty();
    let agent_choice = AnswerAgentChoice::from(agent_choice);
    let graph_ids = || {
        ids([
            "knowledgeGraph.localModel",
            "knowledgeGraph.acceleration",
            "knowledgeGraph.agent",
            "knowledgeGraph.model",
            "knowledgeGraph.effort",
        ])
    };
    let opens = core.clone();
    let graph_card = if supported {
        tile!(SettingsCard, "knowledgeGraph.enabled", {
            icon: glyph(BRAIN),
            search_ids: graph_ids(),
            checked: is_ready,
            onchange: move |value: bool| {
                let switched = if value {
                    serde_json::json!({ "enabled": true, "indexingEnabled": true })
                } else {
                    serde_json::json!({ "enabled": false })
                };
                update_global.save(change("knowledgeGraph", switched));
            },
            requirement: (!indexing_enabled).then(|| t!("Needs indexing")),
            test_id: "knowledge-graph-card",
            if is_ready {
                {tile!(CardChoiceRow, "knowledgeGraph.localModel", {
                    options: EMBEDDING_MODELS
                        .iter()
                        .map(|option| {
                            let test_id = format!("embedding-model-{}", option.id);
                            option_with_id(option.id, option.tier_label.show(), test_id)
                        })
                        .collect::<Vec<_>>(),
                    value: embedding_model.id,
                    onchange: saves(update_global, "knowledgeGraph.localModel"),
                    test_id: "embedding-model-choice",
                })}
                if let Some(model) = model {
                    EmbeddingModelStatus { model, active_backend }
                }
                CardLinkRow {
                    label: t!("License"),
                    links,
                    onopen: move |href: String| open_external(&opens, href),
                    test_id: "embedding-model-license",
                }
                {tile!(CardChoiceRow, "knowledgeGraph.acceleration", {
                    options: vec![
                        option_with_id(
                            KnowledgeGraphAcceleration::Auto,
                            t!("Auto", context: "acceleration"),
                            "knowledge-graph-acceleration-auto".to_owned(),
                        ),
                        option_with_id(
                            KnowledgeGraphAcceleration::Gpu,
                            "GPU".to_owned(),
                            "knowledge-graph-acceleration-gpu".to_owned(),
                        ),
                        option_with_id(
                            KnowledgeGraphAcceleration::Cpu,
                            "CPU".to_owned(),
                            "knowledge-graph-acceleration-cpu".to_owned(),
                        ),
                    ],
                    value: acceleration,
                    onchange: saves(update_global, "knowledgeGraph.acceleration"),
                    test_id: "knowledge-graph-acceleration-choice",
                })}
                if let Some(platform_note) = platform_note {
                    CardTile { class: "text-xs text-fg-muted", test_id: "semantic-status", {platform_note} }
                }
                if no_agent {
                    CardStatusRow {
                        label: t!("Agent"),
                        value: t!("Needs a supported agent"),
                        test_id: "knowledge-graph-no-agent",
                    }
                } else {
                    AnswerAgentRows {
                        choice: agent_choice,
                        capable_agents,
                        onchange: move |patch: AnswerAgentPatch| update_global.save(change("knowledgeGraph", patch)),
                        settings: AnswerAgentSettings {
                            agent: setting_props!("knowledgeGraph.agent"),
                            model: setting_props!("knowledgeGraph.model"),
                            effort: setting_props!("knowledgeGraph.effort"),
                        },
                        test_id_prefix: "knowledge-graph-answer",
                    }
                }
            }
        })
    } else {
        tile!(SettingsCard, "knowledgeGraph.enabled", {
            icon: glyph(BRAIN),
            search_ids: graph_ids(),
            tag: knowledge_graph_unavailable_tag(),
            test_id: "knowledge-graph-card",
            CardTile { test_id: "knowledge-graph-unsupported",
                p { class: "text-xs text-fg-secondary", {computer.knowledge_graph_unsupported_line()} }
            }
        })
    };

    let is_rebuilding = rebuilding();
    let lines = source_lines(status, summaries_on, code_on, &needs, move |path, value| {
        update_global.save(change(path, value));
    });
    rsx! {
        div { class: "space-y-4",
            {graph_card}
            {tile!(SettingsCard, "knowledgeGraph.indexingEnabled", {
                icon: glyph(DATABASE),
                search_ids: ids(["knowledgeGraph.taskSummaries", "knowledgeGraph.sourceCode"]),
                checked: indexing_enabled,
                onchange: saves(update_global, "knowledgeGraph.indexingEnabled"),
                test_id: "index-card",
                if indexing_enabled {
                    CardSourceList { lines, test_id: "index-sources" }
                    CardTile {
                        class: "flex items-center justify-between gap-3",
                        test_id: "knowledge-graph-rebuild-row",
                        div { class: "min-w-0",
                            div { class: SETTING_LABEL_CLASS, {t!("Rebuild the index")} }
                            p { class: "{SETTING_DESCRIPTION_CLASS} mt-0.5",
                                {t!("Reads every source again, in every project.")}
                            }
                        }
                        button {
                            r#type: "button",
                            onclick: ask_to_rebuild,
                            disabled: is_rebuilding || planning(),
                            "data-testid": "knowledge-graph-rebuild-index",
                            class: "inline-flex flex-shrink-0 items-center gap-1.5 rounded-md border border-edge-input bg-surface-control px-2.5 py-1 text-xs font-medium text-fg-secondary transition-colors hover:border-accent/50 hover:bg-accent/10 hover:text-fg disabled:opacity-50",
                            Icon {
                                icon: ROTATE_CCW,
                                size: 13.0,
                                class: if is_rebuilding { "animate-spin" } else { "" },
                            }
                            if is_rebuilding {
                                {t!("Rebuilding...")}
                            } else {
                                {t!("Rebuild")}
                            }
                        }
                    }
                }
            })}
            if let Some(count) = rebuild_ask() {
                ConfirmDialog {
                    test_id: "rebuild-confirm",
                    icon: rsx! {
                        Icon { icon: ROTATE_CCW, size: 16.0, class: "text-accent-fg" }
                    },
                    title: t!("Rebuild everything?"),
                    message: rebuild_message(count),
                    confirm_label: t!("Rebuild"),
                    onconfirm: move |_| run_rebuild(),
                    oncancel: move |()| rebuild_ask.set(None),
                }
            }
        }
    }
}

#[expect(clippy::cast_precision_loss, reason = "a batch is a few summaries")]
fn rebuild_message(count: Number) -> String {
    let calls = (count.get() / SUMMARY_BATCH_SIZE as f64).ceil();
    t!(
        "Conversations, tasks, commits, summaries and source code are all rebuilt, in every project. {rebuildAsk, plural, one {The # summary written with an earlier model is rewritten} other {The # summaries written with an earlier model are rewritten}}, about {rewriteCalls, plural, one {# call} other {# calls}} in the background.",
        rebuildAsk = count.get(),
        rewriteCalls = calls
    )
}

fn source_lines(
    status: Option<&KnowledgeGraphStatus>,
    summaries_on: bool,
    code_on: bool,
    needs: &SourceRequirements,
    save: impl Fn(&str, bool) + Copy + 'static,
) -> Vec<CardSource> {
    let sources = status.and_then(|status| status.sources);
    let always_on = |label, source, progress_label, test_id: &str| CardSource {
        label,
        test_id: Some(test_id.to_owned()),
        ..always_on_line(source, progress_label).into()
    };
    let switch = |checked, search_id: &str, path: &'static str| {
        Some(CardSourceToggle {
            checked,
            onchange: EventHandler::new(move |value| save(path, value)),
            test_id: Some(format!("setting-row-{search_id}")),
        })
    };
    let summaries = setting_props!("knowledgeGraph.taskSummaries");
    let code = setting_props!("knowledgeGraph.sourceCode");
    let summaries_state = summaries_line(
        summaries_on,
        status.and_then(|status| status.summaries.as_ref()),
        needs.summaries.as_deref(),
    );
    let code_state = code_line(
        status.and_then(|status| status.code.as_ref()),
        needs.code.as_deref(),
    );
    vec![
        always_on(
            t!("Conversations"),
            sources.as_ref().map(|sources| &sources.conversations),
            t!("Conversations embedded"),
            "index-source-conversations",
        ),
        always_on(
            t!("Tasks"),
            sources.as_ref().map(|sources| &sources.tasks),
            t!("Tasks embedded"),
            "index-source-tasks",
        ),
        always_on(
            t!("Commits"),
            sources.as_ref().map(|sources| &sources.commits),
            t!("Commits indexed"),
            "index-source-commits",
        ),
        CardSource {
            label: summaries.label,
            info: Some(summaries_info().show()),
            toggle: switch(
                summaries_on,
                summaries.search_id,
                "knowledgeGraph.taskSummaries",
            ),
            test_id: Some("index-source-summaries".to_owned()),
            ..summaries_state.into()
        },
        CardSource {
            label: code.label,
            info: Some(code_info().show()),
            toggle: switch(code_on, code.search_id, "knowledgeGraph.sourceCode"),
            test_id: Some("index-source-code".to_owned()),
            ..code_state.into()
        },
    ]
}

#[component]
fn EmbeddingModelStatus(
    model: KnowledgeGraphModelStatus,
    active_backend: Option<String>,
) -> Element {
    let name = model.display_name;
    match model.state {
        KnowledgeGraphModelState::Ready => {
            let size = model.approx_size_mb.to_string();
            let value = match active_backend.filter(|backend| !backend.is_empty()) {
                Some(backend) => t!(
                    "{displayName}, {approxSizeMb} MB, {activeBackend}",
                    displayName = name,
                    approxSizeMb = size,
                    activeBackend = backend
                ),
                None => t!(
                    "{displayName}, {approxSizeMb} MB",
                    displayName = name,
                    approxSizeMb = size
                ),
            };
            rsx! {
                CardStatusRow {
                    label: t!("Local model"),
                    value,
                    tone: CardStatusTone::Ready,
                    test_id: "embedding-model-card",
                    value_test_id: "embedding-model-ready",
                }
            }
        }
        KnowledgeGraphModelState::Error => rsx! {
            CardStatusRow {
                label: t!("Download failed"),
                value: name,
                tone: CardStatusTone::Failure,
                test_id: "embedding-model-card",
            }
        },
        KnowledgeGraphModelState::Absent | KnowledgeGraphModelState::Downloading => {
            let progress = model.progress.map_or(0.0, Number::get);
            let percent = if model.state == KnowledgeGraphModelState::Downloading {
                (progress * 100.0).floor().min(100.0)
            } else {
                0.0
            };
            rsx! {
                CardStatusRow {
                    label: t!("Downloading"),
                    value: t!("{percent}%, {displayName}", percent = percent, displayName = name),
                    percent,
                    progress_label: t!("Search model downloaded"),
                    test_id: "embedding-model-card",
                }
            }
        }
    }
}
