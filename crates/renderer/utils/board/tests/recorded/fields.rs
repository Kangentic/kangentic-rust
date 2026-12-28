use std::cell::RefCell;

use futures_util::FutureExt;
use futures_util::future::ready;
use jiff::{Timestamp, tz::TimeZone};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::CrashNotice;
use kangentic_ui_utils_board::agent_pane_open::*;
use kangentic_ui_utils_board::crash_notice::*;
use kangentic_ui_utils_board::dictation_anchor::*;
use kangentic_ui_utils_board::diff_clipboard::*;
use kangentic_ui_utils_board::escape_ownership::*;
use kangentic_ui_utils_board::guest_text_target::*;
use kangentic_ui_utils_board::terminal_anchor_registry::TerminalAnchors;
use kangentic_ui_utils_board::text_target::*;
use serde_json::{Value, json};

use crate::fake_page::{FakeElement, FakePage};
use crate::{cases, check};

fn page(case: &Case) -> FakePage {
    FakePage::new(case.argument(0))
}

fn field(page: &FakePage) -> FakeElement {
    page.find(Some("field")).unwrap()
}

#[test]
fn text_targets() {
    check("text-targets", |case| {
        let element = page(case).find(case.argument::<Option<String>>(1).as_deref());
        let asked = element.as_ref();
        json!([
            is_password_field(asked),
            is_content_editable_target(asked),
            is_text_target(asked),
            may_auto_submit(asked),
            resolve_focused_text_target(element.clone()).map(|element| element.id()),
            resolve_focused_content_editable(element.clone()).map(|element| element.id()),
        ])
    });
    check("decode-bytes", |case| {
        decode_bytes_for_text_target(&case.argument::<String>(0))
    });
    assert_eq!(TEXT_TARGET_DENY_ATTRIBUTE, "data-no-text-target");
}

#[test]
fn writing_to_a_field() {
    check("apply-bytes", |case| {
        let page = page(case);
        let changed = apply_bytes_to_text_target(&field(&page), &case.argument::<String>(1));
        json!([changed, page.log()])
    });
    check("write-text-target", |case| {
        let page = page(case);
        let written =
            write_text_target(&field(&page), &case.argument::<String>(1), case.argument(2));
        json!([written, submit_text_target(&field(&page)), page.log()])
    });
    check("compose-text-target-value", |case| {
        let input: Value = case.argument(0);
        let place = |key: &str| usize::try_from(input[key].as_u64().unwrap()).unwrap();
        compose_text_target_value(ComposeTextTargetInput {
            base_value: input["baseValue"].as_str().unwrap(),
            anchor_start: place("anchorStart"),
            anchor_end: place("anchorEnd"),
            text: input["text"].as_str().unwrap(),
        })
    });
    check("write-content-editable", |case| {
        let page = page(case);
        let element = page.find(Some(&case.argument::<String>(1))).unwrap();
        let written = write_content_editable(
            &page,
            &element,
            &case.argument::<String>(2),
            case.argument(3),
        );
        json!([written, page.log()])
    });
}

#[test]
fn backspace_cuts_an_emoji_in_half_as_the_original_does() {
    // JSON cannot hold half an emoji, so no recording has this. JavaScript's `slice` gives the first half.
    let page = FakePage::new(
        json!({ "nodes": [{ "id": "field", "tag": "INPUT", "value": "🚀", "selection": [2, 2] }] }),
    );
    assert!(apply_bytes_to_text_target(&field(&page), "\x7f"));
    assert_eq!(page.log()[0], json!(["value", "field", "\u{fffd}"]));
    assert_eq!(page.log()[1], json!(["cursor", "field", 1, 1]));
}

#[test]
fn guest_fields() {
    // The original hands the guest's answer on as it is. The port reads the same answer into a type.
    for case in cases("probe-guest-field") {
        let page = page(&case);
        let guest = page.find(Some("guest")).unwrap();
        let probe = probe_guest_field(&guest);
        assert_eq!(
            page.log().len(),
            1,
            "the script starts before anyone waits for it"
        );
        let probe = probe.now_or_never().unwrap();
        let probe = probe.map(|probe| match probe {
            GuestFieldProbe::Accepted {
                value,
                selection_start,
                selection_end,
                rect,
                rich_text,
            } => json!({
                "eligible": true, "reason": "ok", "richText": rich_text, "value": value,
                "selectionStart": selection_start, "selectionEnd": selection_end, "rect": rect,
            }),
            GuestFieldProbe::Refused { reason, rect: None } => {
                json!({ "eligible": false, "reason": reason })
            }
            GuestFieldProbe::Refused { reason, rect } => {
                json!({ "eligible": false, "reason": reason, "rect": rect })
            }
        });
        case.assert_returns(&json!([probe, page.log()]));
    }
    check("write-guest-field", |case| {
        let page = page(case);
        let guest = page.find(Some("guest")).unwrap();
        let writing = write_guest_field(
            &guest,
            &case.argument::<String>(1),
            case.argument(2),
            case.argument(3),
        );
        assert_eq!(
            page.log().len(),
            1,
            "the script starts before anyone waits for it"
        );
        json!([writing.now_or_never().unwrap(), page.log()])
    });
}

#[test]
fn dictation_anchor() {
    check("resolve-dictation-anchor", |case| {
        let page = page(case);
        let terminals = TerminalAnchors::default();
        let target: Option<Value> = case.argument(1);
        let id = target.as_ref().and_then(|target| target["id"].as_str());
        let element = page.find(id);
        let kind = target
            .as_ref()
            .map(|target| target["kind"].as_str().unwrap());
        let is_terminal = kind == Some("terminal");
        let _registration =
            terminals.register(Some("session"), element.clone().filter(|_| is_terminal));
        let target = kind.map(|kind| match kind {
            "input" => DictationAnchorTarget::Input {
                element: element.unwrap(),
            },
            "guest" => DictationAnchorTarget::Guest {
                webview: element.unwrap(),
                rect: GuestFieldRect {
                    left: 10.0,
                    top: 20.0,
                    width: 30.0,
                    height: 5.0,
                },
            },
            _ => DictationAnchorTarget::Terminal {
                session_id: "session".to_owned(),
            },
        });
        resolve_dictation_anchor(target.as_ref(), &page, &terminals)
    });
    check("place-dictation-chip", |case| {
        place_dictation_chip(&case.argument(0))
    });
    assert_eq!(ANCHOR_BOUNDS_ATTRIBUTE, "data-anchor-bounds");
}

#[test]
fn escape_ownership() {
    check("escape-owned-elsewhere", |case| {
        let page = page(case);
        let target = page.find(case.argument::<Option<String>>(2).as_deref());
        escape_owned_elsewhere(&page, case.argument(1), target.as_ref())
    });
}

struct Side {
    has_focus: bool,
    text: String,
}

impl Side {
    fn read(value: &Value) -> Self {
        Self {
            has_focus: value["focus"].as_bool().unwrap(),
            text: value["text"].as_str().unwrap_or_default().to_owned(),
        }
    }
}

impl DiffSide for Side {
    fn has_text_focus(&self) -> bool {
        self.has_focus
    }
    fn selected_text(&self) -> String {
        self.text.clone()
    }
}

#[test]
fn diff_selection() {
    check("diff-selection", |case| {
        let modified = Side::read(&case.argument(0));
        let original = Side::read(&case.argument(1));
        let preferred = case.argument::<Option<Value>>(2).as_ref().map(Side::read);
        let preferred = preferred.as_ref().map(|side| side as &dyn DiffSide);
        let mut copied: Vec<String> = Vec::new();
        copy_diff_selection(&modified, &original, preferred, |text| {
            copied.push(text.to_owned())
        });
        json!([
            get_diff_selection_text(&modified, &original, preferred),
            copied
        ])
    });
}

#[test]
fn crash_notices() {
    for (fixture, time_zone) in [
        ("crash-notice-toast", "America/New_York"),
        ("crash-notice-toast-tokyo", "Asia/Tokyo"),
    ] {
        let time_zone = TimeZone::get(time_zone).unwrap();
        check(fixture, |case| {
            let notice: CrashNotice = case.argument(0);
            let now: Timestamp = case.argument::<String>(1).parse().unwrap();
            crash_notice_toast(&notice, now, &time_zone, |crashed_at| {
                assert_eq!(Some(crashed_at), notice.crashed_at.as_deref());
                "CLOCK".to_owned()
            })
        });
    }
    check("show-waiting-crash-notice", |case| {
        let answer = match case.argument::<Value>(0) {
            Value::String(message) => Err(message),
            notice => Ok(serde_json::from_value::<Option<CrashNotice>>(notice).unwrap()),
        };
        let mut shown: Vec<String> = Vec::new();
        let show = |notice: &CrashNotice| {
            let toast =
                crash_notice_toast(notice, Timestamp::UNIX_EPOCH, &TimeZone::UTC, str::to_owned);
            shown.push(toast.title);
        };
        show_waiting_crash_notice(ready(answer), show)
            .now_or_never()
            .unwrap();
        shown
    });
}

struct Panes {
    is_open: bool,
    calls: RefCell<Vec<Value>>,
}

impl BrowserPanes for Panes {
    fn is_browser_open(&self, _: &str) -> bool {
        self.is_open
    }
    fn set_browser_open(&self, owner_key: &str, open: bool, hold: bool) {
        self.calls.borrow_mut().push(json!([owner_key, open, hold]));
    }
}

#[test]
fn agent_pane_open() {
    check("agent-pane-open", |case| {
        let panes = Panes {
            is_open: case.argument(0),
            calls: RefCell::default(),
        };
        apply_agent_pane_open("task", case.argument(1), &panes);
        panes.calls.into_inner()
    });
}
