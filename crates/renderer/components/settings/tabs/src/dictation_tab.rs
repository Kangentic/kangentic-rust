//! Push-to-talk, and the models that write what was said: `DictationTab.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_domain::dictation::{
    DictationPreset, NO_MODEL, effective_mode, license_links, order_languages, preset_slots,
};
use kangentic_shared_types::{
    AppConfig, DictationAccuracyLabel, DictationConfig, DictationEngineMode, DictationInfo,
    DictationMode, DictationModelOption, DictationModelProgress, DictationModelProgressStatus,
    Number, OrUnknown,
};
use kangentic_ui_common::asking::{Show as _, ask, go_on, use_life};
use kangentic_ui_common::controls::segmented_control::SegmentedControlOption;
use kangentic_ui_common::fields::setting_text::SETTING_LABEL_CLASS;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::icon::{AUDIO_LINES, MIC, PENCIL};
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardChoiceRow, CardLink, CardLinkRow, CardRow, CardSource, CardSourceList, CardSourceTone,
    CardTile, CardToggleRow, InfoTip, SettingsCard,
};
use kangentic_ui_settings_panel::settings::shared::{
    Select, SelectOption, SettingTextInput, SettingTextInputKind,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_utils_board::input::keybindings::format_combo;
use kangentic_ui_utils_text::input::push_to_talk_buttons::push_to_talk_combo;
use kangentic_window_api::messages::dictation::GetInfo;
use serde_json::json;

use crate::app::use_settings_tabs_app;
use crate::fields::tile::{change, choice, glyph, ids, saves, tile, typed};

const LIVE_MODEL_DESCRIPTION: Message =
    msg!("Preview while you speak: streaming is instant, chunked is accurate.");
const REFINEMENT_MODEL_DESCRIPTION: Message = msg!(
    "Refines the live draft into the accurate result on release. None keeps the live text as-is."
);
const NO_MODEL_TEXT: Message = msg!("None", context: "no dictation model");
const CLOUD_ENDPOINT_TEXT: Message = msg!("Cloud endpoint");

/// The refinement's choice that is no model.
const CLOUD_REFINEMENT: &str = "cloud";

const fn accuracy_text(label: DictationAccuracyLabel) -> Message {
    match label {
        DictationAccuracyLabel::BestAccuracy => msg!("Best accuracy"),
        DictationAccuracyLabel::HighAccuracy => msg!("High accuracy"),
        DictationAccuracyLabel::GoodAccuracy => msg!("Good accuracy"),
        DictationAccuracyLabel::FairAccuracy => msg!("Fair accuracy"),
        DictationAccuracyLabel::BasicAccuracy => msg!("Basic accuracy"),
    }
}

/// The models that know the language, the most accurate first, and then the choices that are no model.
fn model_options(
    models: &[DictationModelOption],
    language: &str,
    others: &[(&str, Message)],
) -> Vec<SelectOption> {
    let mut models: Vec<_> = models
        .iter()
        .filter(|model| speaks(model, language))
        .collect();
    models.sort_by(|first, second| {
        second
            .accuracy_rank
            .get()
            .total_cmp(&first.accuracy_rank.get())
    });
    let named = models.into_iter().map(|model| {
        let text = t!(
            "{displayName} - {accuracyLabel} ({sizeMb} MB)",
            displayName = &model.display_name,
            accuracyLabel = accuracy_text(model.accuracy_label).show(),
            sizeMb = model.size_mb.to_string()
        );
        SelectOption::new(&model.id, text)
    });
    let others = others
        .iter()
        .map(|(value, text)| SelectOption::new(*value, text.show()));
    named.chain(others).collect()
}

fn speaks(model: &DictationModelOption, language: &str) -> bool {
    model.languages.iter().any(|code| code == language)
}

fn percent_of(downloaded: Option<Number>, total: Option<Number>) -> f64 {
    match (downloaded, total) {
        (Some(downloaded), Some(total)) if total > 0.0 => {
            (downloaded.get() / total.get() * 100.0).floor().min(100.0)
        }
        _ => 0.0,
    }
}

fn model_of<'info>(
    info: &'info DictationInfo,
    model_id: Option<&str>,
) -> Option<&'info DictationModelOption> {
    let model_id = model_id.filter(|model_id| !model_id.is_empty())?;
    let mut models = info.live_models.iter().chain(&info.final_models);
    models.find(|model| model.id == model_id)
}

/// One of the two models a dictation uses.
struct ModelSlot<'info> {
    label: String,
    progress_label: String,
    description: Message,
    model_id: Option<&'info str>,
    test_id: &'static str,
}

fn model_line(
    slot: ModelSlot<'_>,
    info: &DictationInfo,
    progress: Option<&DictationModelProgress>,
) -> CardSource {
    let base = CardSource {
        label: slot.label,
        info: Some(slot.description.show()),
        test_id: Some(slot.test_id.to_owned()),
        ..CardSource::default()
    };
    if slot.model_id == Some(CLOUD_REFINEMENT) {
        return CardSource {
            value: Some(CLOUD_ENDPOINT_TEXT.show()),
            ..base
        };
    }
    let Some(model) = model_of(info, slot.model_id) else {
        return CardSource {
            value: Some(NO_MODEL_TEXT.show()),
            tone: CardSourceTone::Muted,
            ..base
        };
    };
    let sized = t!(
        "{displayName}, {sizeMb} MB",
        displayName = &model.display_name,
        sizeMb = model.size_mb.to_string()
    );
    if info.installed_models.contains(&model.id) {
        return CardSource {
            value: Some(sized),
            tone: CardSourceTone::Ready,
            ..base
        };
    }
    let progress = progress.filter(|progress| progress.model_id == model.id);
    match progress.map(|progress| (progress.status, progress)) {
        Some((DictationModelProgressStatus::Error, progress)) => CardSource {
            info: progress.error.clone().or(base.info),
            value: Some(model.display_name.clone()),
            tone: CardSourceTone::Caution,
            problem: Some(t!("Download failed")),
            ..base
        },
        Some((DictationModelProgressStatus::Downloading, progress)) => {
            let percent = percent_of(progress.model_downloaded_bytes, progress.model_total_bytes);
            CardSource {
                value: Some(t!(
                    "{displayName}, {percent}%",
                    displayName = &model.display_name,
                    percent = percent
                )),
                percent: Some(percent),
                progress_label: Some(slot.progress_label),
                ..base
            }
        }
        _ => CardSource {
            value: Some(sized),
            tone: CardSourceTone::Muted,
            ..base
        },
    }
}

/// What main is asked about, with nothing left out.
fn asked_config(chosen: &DictationConfig) -> DictationConfig {
    let language = chosen.language.clone();
    DictationConfig {
        enabled: Some(chosen.enabled.unwrap_or(false)),
        engine_mode: chosen.engine_mode.clone(),
        mode: chosen.mode.clone(),
        model_id: Some(chosen.model_id.clone().flatten()),
        live_model_id: Some(chosen.live_model_id.clone().flatten()),
        language: Some(language.unwrap_or_else(|| "en".to_owned())),
        ..DictationConfig::default()
    }
}

/// What main says about these settings, asked again when a download has gone on to another model.
fn use_info(
    chosen: DictationConfig,
    progress: Option<Shared<DictationModelProgress>>,
) -> Option<Shared<DictationInfo>> {
    let core = use_core();
    let info = use_signal(|| None::<Shared<DictationInfo>>);
    let asks = core.clone();
    use_effect_on(chosen.clone(), move |chosen: &DictationConfig| {
        let life = Life::default();
        let ends = life.clone().end_on_drop();
        let (core, config) = (asks.clone(), asked_config(chosen));
        drop(go_on(async move {
            let answer = ask(&core, GetInfo { config }).await;
            if !life.is_over() {
                info.show(answer.ok().map(Shared::from));
            }
        }));
        Some(ends)
    });
    let life = use_life();
    let downloading = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    use_effect_on((progress, chosen), move |(progress, chosen)| {
        let current = progress
            .as_ref()
            .filter(|progress| progress.status == DictationModelProgressStatus::Downloading)
            .map(|progress| progress.model_id.clone());
        let before = downloading.replace(current.clone());
        if before.is_some() && before != current {
            let (core, config, life) = (core.clone(), asked_config(chosen), life.clone());
            drop(go_on(async move {
                let answer = ask(&core, GetInfo { config }).await;
                if !life.is_over() {
                    info.show(answer.ok().map(Shared::from));
                }
            }));
        }
    });
    info()
}

#[component]
pub fn DictationTab(global_config: Shared<AppConfig>, onopen_hotkeys: EventHandler<()>) -> Element {
    let tabs = use_settings_tabs_app();
    let is_mac = use_outside().is_mac();
    let update_global = use_scoped_update(SettingScope::Global);
    let dictation = global_config.dictation.clone().unwrap_or_default();
    let enabled = dictation.enabled.unwrap_or(false);
    let progress = use_store(&tabs.dictation, |state| state.model_progress.clone());
    // Only what main is asked about: another setting asks nothing. No engine and the one it stands for are the same.
    let engine_mode = dictation.engine_mode.clone();
    let chosen = DictationConfig {
        enabled: dictation.enabled,
        engine_mode: Some(engine_mode.unwrap_or_else(|| DictationEngineMode::Auto.into())),
        mode: dictation.mode.clone(),
        model_id: dictation.model_id.clone(),
        live_model_id: dictation.live_model_id.clone(),
        language: dictation.language.clone(),
        ..DictationConfig::default()
    };
    let info = use_info(chosen, progress.clone());

    let push_to_talk = push_to_talk_combo(Some(&global_config.hotkey_overrides));
    let push_to_talk = if push_to_talk.is_empty() {
        t!("an unbound key")
    } else {
        format_combo(push_to_talk, is_mac)
    };
    let release_buffer = dictation.release_buffer_ms.map_or(250.0, Number::get);
    let mut card_ids = ids(["dictation.releaseBufferMs", "dictation.autoSubmit"]);
    if !enabled {
        card_ids.extend(ids(["dictation.language", "dictation.remote"]));
    }
    let worker_note = info.as_ref().filter(|info| info.worker_unavailable).map(|info| {
        let error = info.worker_error.clone();
        match error.filter(|error| !error.is_empty()) {
            Some(error) => t!(
                "Dictation stopped after repeated crashes ({workerError}). Restart Kangentic to try again.",
                workerError = error
            ),
            None => t!("Dictation stopped after repeated crashes. Restart Kangentic to try again."),
        }
    });
    rsx! {
        div { class: "space-y-4",
            {tile!(SettingsCard, "dictation.enabled", {
                icon: glyph(MIC),
                search_ids: card_ids,
                checked: enabled,
                onchange: saves(update_global, "dictation.enabled"),
                if enabled {
                    CardTile { class: "flex items-center gap-3",
                        div { class: "flex min-w-0 flex-1 items-center gap-1.5",
                            span { class: SETTING_LABEL_CLASS, {t!("Push-to-talk")} }
                            InfoTip {
                                label: t!("Push-to-talk"),
                                text: t!("Hold to record; release to insert the transcription. Rebind it in Hotkeys."),
                            }
                        }
                        Tooltip {
                            label: t!("Rebind in the Hotkeys settings"),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| onopen_hotkeys.call(()),
                                    "data-testid": "dictation-rebind-cta",
                                    class: "inline-flex flex-shrink-0 items-center gap-2 whitespace-nowrap rounded border border-edge-input bg-surface-control px-2 py-1 text-xs text-fg-secondary transition-colors hover:border-accent hover:text-fg",
                                    ..tip,
                                    span { class: "font-medium", {push_to_talk.clone()} }
                                    span { class: "inline-flex items-center gap-1 text-fg-faint",
                                        Icon { icon: PENCIL, size: 12.0 }
                                        " "
                                        {t!("Rebind")}
                                    }
                                }
                            },
                        }
                    }
                    {tile!(CardRow, "dictation.releaseBufferMs", {
                        div { class: "flex items-center gap-3",
                            input {
                                r#type: "range",
                                min: "0",
                                max: "500",
                                step: "50",
                                value: release_buffer.to_string(),
                                oninput: move |event: FormEvent| {
                                    let milliseconds = typed(&event, &release_buffer.to_string());
                                    let milliseconds = milliseconds.parse().unwrap_or(0.0);
                                    update_global.save(change("dictation.releaseBufferMs", Number::new(milliseconds)));
                                },
                                aria_label: t!("Release buffer"),
                                "data-testid": "dictation-release-buffer",
                                class: "h-1.5 w-40 cursor-pointer accent-[var(--kng-accent)]",
                            }
                            span { class: "w-12 shrink-0 text-right text-xs tabular-nums text-fg-secondary",
                                if release_buffer == 0.0 {
                                    {t!("Off", context: "release buffer")}
                                } else {
                                    {t!("{releaseBufferMs} ms", releaseBufferMs = release_buffer)}
                                }
                            }
                        }
                    })}
                    {tile!(CardToggleRow, "dictation.autoSubmit", {
                        checked: dictation.auto_submit.unwrap_or(true),
                        onchange: saves(update_global, "dictation.autoSubmit"),
                    })}
                }
            })}
            if enabled {
                SettingsCard {
                    icon: glyph(AUDIO_LINES),
                    label: t!("Transcription"),
                    description: t!("Runs on this machine unless you choose a cloud refinement."),
                    search_ids: ids(["dictation.language", "dictation.remote"]),
                    if let Some(worker_note) = worker_note {
                        CardTile { class: "text-xs text-red-400", test_id: "dictation-worker-unavailable", {worker_note} }
                    }
                    if let Some(info) = info {
                        TranscriptionRows { dictation, info, progress }
                    }
                }
            }
        }
    }
}

/// What the original draws in its card once main has answered.
#[component]
fn TranscriptionRows(
    dictation: DictationConfig,
    info: Shared<DictationInfo>,
    progress: Option<Shared<DictationModelProgress>>,
) -> Element {
    let core = use_core();
    let update_global = use_scoped_update(SettingScope::Global);
    let save =
        move |change_of: serde_json::Value| update_global.save(change("dictation", change_of));
    let is_cloud = dictation.engine_mode == Some(DictationEngineMode::Remote.into());
    let picked = |model: &Option<Option<String>>, selected: &Option<String>| {
        let model = model.clone().flatten().or_else(|| selected.clone());
        model.unwrap_or_else(|| NO_MODEL.to_owned())
    };
    let live_value = picked(&dictation.live_model_id, &info.selected_live_model_id);
    let final_value = if is_cloud {
        CLOUD_REFINEMENT.to_owned()
    } else {
        picked(&dictation.model_id, &info.selected_final_model_id)
    };
    let models = || info.live_models.iter().chain(&info.final_models);
    let mut codes: Vec<&str> = models()
        .flat_map(|model| &model.languages)
        .map(String::as_str)
        .collect();
    if codes.is_empty() {
        codes.push("en");
    }
    let languages: Vec<_> = order_languages(&codes)
        .map(|language| SelectOption::new(language.code, language.label.show()))
        .collect();
    let language = dictation
        .language
        .clone()
        .unwrap_or_else(|| "en".to_owned());
    let mode = effective_mode(&asked_config(&dictation), info.tier);
    let is_custom = mode == DictationMode::Custom;

    let apply_mode = {
        let (mode, language) = (mode.clone(), language.clone());
        move |next: OrUnknown<DictationMode>| {
            if next != DictationMode::Custom {
                save(json!({ "mode": next, "engineMode": "auto" }));
                return;
            }
            // Custom starts on the models that run now.
            let running = match mode.known() {
                Some(DictationMode::Custom) => return save(json!({ "mode": "custom" })),
                Some(DictationMode::Balanced) => DictationPreset::Balanced,
                Some(DictationMode::Fast) => DictationPreset::Fast,
                Some(DictationMode::Accurate) | None => DictationPreset::Accurate,
            };
            let running = preset_slots(running, &language);
            save(json!({
                "mode": "custom", "liveModelId": running.live_model_id, "modelId": running.model_id,
            }));
        }
    };
    let apply_language = {
        let (info, live_value, final_value) =
            (info.clone(), live_value.clone(), final_value.clone());
        move |next: String| {
            if !is_custom {
                save(json!({ "language": next, "engineMode": "auto" }));
                return;
            }
            let knows = |models: &[DictationModelOption], model_id: &str| {
                let model = models.iter().find(|model| model.id == model_id);
                model.is_some_and(|model| speaks(model, &next))
            };
            let live_ok = live_value == NO_MODEL || knows(&info.live_models, &live_value);
            let final_ok = final_value == NO_MODEL
                || final_value == CLOUD_REFINEMENT
                || knows(&info.final_models, &final_value);
            if live_ok && final_ok {
                save(json!({ "language": next }));
            } else {
                let light = preset_slots(DictationPreset::Fast, &next);
                save(json!({
                    "language": next, "engineMode": "auto",
                    "liveModelId": light.live_model_id, "modelId": light.model_id,
                }));
            }
        }
    };

    let final_model_id = if is_cloud {
        Some(CLOUD_REFINEMENT)
    } else {
        info.selected_final_model_id.as_deref()
    };
    let live_slot = ModelSlot {
        label: t!("Live model"),
        progress_label: t!("Live model downloaded"),
        description: LIVE_MODEL_DESCRIPTION,
        model_id: info.selected_live_model_id.as_deref(),
        test_id: "dictation-live-model-line",
    };
    let refinement_slot = ModelSlot {
        label: t!("Refinement model"),
        progress_label: t!("Refinement model downloaded"),
        description: REFINEMENT_MODEL_DESCRIPTION,
        model_id: final_model_id,
        test_id: "dictation-refinement-model-line",
    };
    let running = [
        info.selected_live_model_id.as_deref(),
        final_model_id.filter(|_| !is_cloud),
    ];
    let running = running
        .into_iter()
        .filter_map(|model_id| model_of(&info, model_id));
    let licenses =
        license_links(&running.map(|model| model.license).collect::<Vec<_>>()).into_iter();
    let licenses: Vec<_> = licenses
        .map(|license| CardLink {
            label: license.name.to_owned(),
            href: license.url.to_owned(),
        })
        .collect();
    let lines =
        [live_slot, refinement_slot].map(|slot| model_line(slot, &info, progress.as_deref()));

    let preset = |mode: DictationMode, preset: DictationPreset| SegmentedControlOption {
        test_id: Some(format!("dictation-preset-{}", mode.as_str())),
        ..choice(mode, preset.label().show(), None)
    };
    let modes = vec![
        preset(DictationMode::Accurate, DictationPreset::Accurate),
        preset(DictationMode::Balanced, DictationPreset::Balanced),
        preset(DictationMode::Fast, DictationPreset::Fast),
        SegmentedControlOption {
            test_id: Some("dictation-preset-custom".to_owned()),
            ..choice(
                DictationMode::Custom,
                t!("Custom", context: "dictation mode"),
                None,
            )
        },
    ];
    let live_options = model_options(&info.live_models, &language, &[(NO_MODEL, NO_MODEL_TEXT)]);
    let final_options = model_options(
        &info.final_models,
        &language,
        &[
            (NO_MODEL, NO_MODEL_TEXT),
            (CLOUD_REFINEMENT, CLOUD_ENDPOINT_TEXT),
        ],
    );
    let remote = dictation.remote.unwrap_or_default();
    rsx! {
        {tile!(CardRow, "dictation.language", {
            Select {
                value: language,
                options: languages,
                onchange: apply_language,
                "data-testid": "dictation-language-select",
            }
        })}
        CardChoiceRow {
            label: t!("Mode"),
            description: t!("A preset picks the live and refinement models for you. Custom lets you pick them."),
            options: modes,
            value: mode,
            onchange: apply_mode,
            test_id: "dictation-preset-choice",
        }
        if is_custom {
            CardRow { label: t!("Live model"), description: LIVE_MODEL_DESCRIPTION.show(),
                Select {
                    value: live_value,
                    options: live_options,
                    onchange: move |model: String| save(json!({ "liveModelId": model })),
                    "data-testid": "dictation-live-model-select",
                }
            }
            CardRow { label: t!("Refinement model"), description: REFINEMENT_MODEL_DESCRIPTION.show(),
                Select {
                    value: final_value,
                    options: final_options,
                    onchange: move |model: String| {
                        if model == CLOUD_REFINEMENT {
                            save(json!({ "engineMode": "remote", "mode": "custom" }));
                        } else {
                            save(json!({ "engineMode": "auto", "modelId": model }));
                        }
                    },
                    "data-testid": "dictation-final-model-select",
                }
                if is_cloud {
                    div { class: "mt-1 space-y-2 pl-3", "data-testid": "dictation-cloud-fields",
                        p { class: "text-xs text-fg-muted",
                            {t!("Only the final clip is sent. The live preview stays on this machine.")}
                        }
                        SettingTextInput {
                            placeholder: "https://api.example.com/v1/audio/transcriptions",
                            value: remote.url.unwrap_or_default(),
                            oncommit: saves(update_global, "dictation.remote.url"),
                            aria_label: t!("Cloud transcription endpoint"),
                        }
                        SettingTextInput {
                            kind: SettingTextInputKind::Password,
                            placeholder: t!("API key (optional)"),
                            value: remote.api_key.map(|key| key.0).unwrap_or_default(),
                            oncommit: saves(update_global, "dictation.remote.apiKey"),
                            aria_label: t!("Cloud transcription API key"),
                        }
                        SettingTextInput {
                            placeholder: t!("Model (optional, e.g. whisper-1)"),
                            value: remote.model.unwrap_or_default(),
                            oncommit: saves(update_global, "dictation.remote.model"),
                            aria_label: t!("Cloud transcription model"),
                        }
                    }
                }
            }
        }
        if !info.worker_unavailable {
            CardSourceList { lines: lines.to_vec(), read_only: true, test_id: "dictation-model-lines" }
        }
        if !licenses.is_empty() {
            CardLinkRow {
                label: t!("License"),
                links: licenses,
                onopen: move |href: String| open_external(&core, href),
                test_id: "dictation-license",
            }
        }
    }
}
