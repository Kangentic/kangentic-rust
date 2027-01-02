use kangentic_shared_domain::pty::*;
use kangentic_shared_domain::templates::*;
use kangentic_shared_domain::terminal::*;
use kangentic_shared_domain::utils::*;
use kangentic_shared_types::{Is, Number, PastedImageCapability};
use proptest::prelude::*;
use serde_json::json;

use crate::{assert_constant, each_case, text};

#[test]
fn tells_shells_apart() {
    each_case("shell-kinds", |case| {
        let name: String = case.argument(0);
        case.assert_returns(&(
            is_cmd_shell(&name),
            is_powershell_shell(&name),
            is_unix_like_shell(&name),
            shell_program_name(&name),
            is_nushell_shell(&name),
            is_fish_shell(&name),
        ));
    });
}

#[test]
fn quotes_for_each_shell() {
    each_case("shell-quotes", |case| {
        let text: String = case.argument(0);
        case.assert_returns(&json!({
            "nushell": quote_for_nushell(&text),
            "fish": quote_for_fish(&text),
            "bare": is_bare_shell_token(&text),
            "pty": sanitize_for_pty(&text),
            "powershellSingle": escape_for_powershell_single_quoted(&text),
            "powershellDouble": escape_for_double_quoted_shell(&text, false),
            "cmd": escape_for_double_quoted_shell(&text, true),
            "percent": escape_percent_for_cmd(&text),
            "executable": quote_cmd_executable(&text),
        }));
    });
}

#[test]
fn names_branches() {
    each_case("slugify", |case| {
        let length: Option<usize> = case.argument(1);
        case.assert_returns(&slugify(
            &case.argument::<String>(0),
            length.unwrap_or(SLUG_LENGTH),
        ));
    });
    each_case("auto-branch-names", |case| {
        let name: String = case.argument(0);
        case.assert_returns(&(
            compute_auto_branch_name(&name, "a1b2c3d4"),
            has_auto_branch_shape(&name),
        ));
    });
}

#[test]
fn lists_the_template_variables() {
    let variables: Vec<_> = TASK_TEMPLATE_VARS
        .iter()
        .map(|info| {
            json!({
                "name": info.name,
                "chip": info.name.chip(),
                "description": info.description.english(),
                "contexts": info.contexts,
                "availability": info.availability.map(|availability| availability.english()),
            })
        })
        .collect();
    assert_constant(
        "template-variables",
        &(
            DEFAULT_SPAWN_PROMPT_TEMPLATE,
            TaskTemplateVarName::ALL,
            &variables,
        ),
    );
    each_case("template-vars-for", |case| {
        let names: Vec<_> = template_vars_for(case.argument(0))
            .map(|info| info.name)
            .collect();
        case.assert_returns(&names);
    });
}

#[test]
fn finds_and_escapes_template_variables() {
    each_case("template-scan", |case| {
        let template: String = case.argument(0);
        let names: Vec<String> = TEMPLATE_VARIABLE
            .captures_iter(&template)
            .map(|found| found[1].to_owned())
            .collect();
        case.assert_returns(&(
            names,
            template_uses_var(&template, TaskTemplateVarName::Title),
        ));
    });
    each_case("template-escapes", |case| {
        let value: String = case.argument(0);
        let escaped: Vec<String> = TemplateEscape::ALL
            .iter()
            .map(|escape| apply_template_escape(&value, *escape))
            .collect();
        case.assert_returns(&escaped);
    });
}

#[test]
fn strips_escape_sequences() {
    each_case("strip-ansi", |case| {
        let text: String = case.argument(0);
        let escapes = strip_ansi_escapes(&text);
        case.assert_returns(&json!({
            "codes": strip_ansi_control_codes(&text),
            "escapes": escapes,
            "transcript": escapes,
            "readable": readable_terminal_text(&text),
            "links": expose_hyperlink_targets(&text),
            "partial": trailing_partial_escape(&text),
        }));
    });
}

#[test]
fn follows_a_sequence_over_two_chunks() {
    each_case("carry-for-partial-escape", |case| {
        case.assert_returns(&carry_for_partial_escape(&case.argument::<String>(0)));
    });
    each_case("skip-truncated-string-sequence", |case| {
        let data: String = case.argument(0);
        case.assert_returns(&&data[skip_truncated_string_sequence(&data)..]);
    });
    each_case("hyperlink-stripper", |case| {
        let mut stripper = HyperlinkStripper::new();
        let chunks: Vec<String> = case.argument(0);
        let stripped: Vec<String> = chunks.iter().map(|chunk| stripper.strip(chunk)).collect();
        case.assert_returns(&stripped);
    });
}

#[test]
fn has_the_same_limits_and_looks() {
    assert_constant(
        "terminal-constants",
        &(
            MAX_LINK_PATHS_PER_ROW,
            MAX_PRINTED_PATH_LENGTH,
            PTY_HOST_LOST_EXIT_CODE,
            PTY_HOST_LOST_NOTICE_WINDOW_MS,
        ),
    );
    each_case("native-terminal-defaults", |case| {
        case.assert_returns(&native_terminal_defaults(&case.argument::<String>(0)));
    });
    each_case("is-previous-terminal-default", |case| {
        case.assert_returns(&is_previous_terminal_default(
            text(case, 0).as_deref(),
            case.argument::<Option<Number>>(1),
        ));
    });
}

#[test]
fn pastes_paths_and_images() {
    each_case("convert-path-for-shell", |case| {
        let [path, shell, platform] = [0, 1, 2].map(|index| case.argument::<String>(index));
        case.assert_returns(&convert_path_for_shell(&path, &shell, &platform));
    });
    each_case("quote-for-shell", |case| {
        case.assert_returns(&quote_for_shell(
            &case.argument::<String>(0),
            text(case, 1).as_deref(),
        ));
    });
    each_case("image-paste", |case| {
        let path: String = case.argument(0);
        let capability: Option<PastedImageCapability> = case.argument(1);
        let capability = capability.as_ref();
        case.assert_returns(&(
            resolve_image_paste_text(&format!("\"{path}\""), &path, capability),
            needs_image_normalization(&path, capability),
        ));
    });
    each_case("format-image-reference", |case| {
        case.assert_returns(&format_image_reference(
            &case.argument::<String>(0),
            text(case, 1).as_deref(),
        ));
    });
    each_case("drop-paste-packets", |case| {
        case.assert_returns(&drop_paste_packets(&case.argument::<Vec<String>>(0)));
    });
}

/// Every character there is, as the places where the width changes.
#[test]
fn counts_cells_as_the_terminal_does() {
    let mut runs: Vec<(u32, u8)> = Vec::new();
    for character in '\0'..=char::MAX {
        let width = wcwidth_v11(character);
        if runs.last().is_none_or(|(_, last)| *last != width) {
            runs.push((character.into(), width));
        }
    }
    assert_constant("terminal-widths", &runs);
}

#[test]
fn knows_input_worth_timing() {
    each_case("round-trip-input", |case| {
        let data: String = case.argument(0);
        case.assert_returns(&(is_single_mouse_report(&data), is_single_keystroke(&data)));
    });
}

/// The texts are the types in `pty-port-protocol.ts`, which has nothing to record.
#[test]
fn writes_the_terminal_messages_as_the_original_does() {
    let written = [
        serde_json::to_string(&ToPtyHostPortMessage::Ack {
            session_id: "s".to_owned(),
            bytes: 3.into(),
        }),
        serde_json::to_string(&FromPtyHostPortMessage::ScrollbackFailed {
            request_id: 1.into(),
            message: "m".to_owned(),
        }),
        serde_json::to_string(&ScrollbackInvokeResult::Returned {
            sent_to_port: Is,
            data: "d".to_owned(),
            is_cut: false,
        }),
    ]
    .map(Result::unwrap);
    assert_eq!(
        written,
        [
            r#"{"type":"ack","sessionId":"s","bytes":3}"#,
            r#"{"type":"scrollbackFailed","requestId":1,"message":"m"}"#,
            r#"{"sentToPort":false,"data":"d"}"#,
        ]
    );
    let sent: ScrollbackInvokeResult = serde_json::from_str(r#"{"sentToPort":true}"#).unwrap();
    assert_eq!(
        sent,
        ScrollbackInvokeResult::SentToPort { sent_to_port: Is }
    );
}

proptest! {
    /// Wherever a chunk ends, nothing is lost and nothing is added.
    #[test]
    fn a_cut_between_chunks_changes_nothing(text in "(\x1b\\]8;;[a-c]{0,3}(\x07|\x1b\\\\)|\x1b\\[[0-9]m|[a-c]| |é|🚀){0,8}", cut in 0..40_usize) {
        let cut = text.char_indices().map(|(index, _)| index).nth(cut).unwrap_or(text.len());
        let mut whole = HyperlinkStripper::new();
        let mut parts = HyperlinkStripper::new();
        prop_assert_eq!(whole.strip(&text), parts.strip(&text[..cut]) + &parts.strip(&text[cut..]));
    }
}
