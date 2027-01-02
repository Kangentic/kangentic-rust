//! What a screen can ask the app for, and what the app tells a window by itself.
//!
//! The original's `window.electronAPI`, one type for each method: `tasks.move` is [`tasks::Move`], and its
//! `tasks.onAutoMoved` is [`tasks::OnAutoMoved`]. A field has the name of the parameter it was.
//!
//! - A parameter that may be missing or `null` is one `Option`, because no handler tells the two apart.
//! - A pop-out's kind and its params are one [`PopOutDescriptor`](kangentic_shared_types::PopOutDescriptor).
//!
//! These have no message:
//!
//! - `sessions.write`, `ackData` and `onData` go through the [`pty_port`](super::pty_port), and
//!   `font.getAvailable` through [`local_fonts`](super::local_fonts). A listener of `onData` is guarded like
//!   one of a push, under [`SESSION_DATA_METHOD`](super::pty_port::SESSION_DATA_METHOD).
//! - `popOut.getDescriptor` and `warmKind`, `language.getBootLocale`, `analytics.errorReportingEnabled`, and
//!   `dev.isEphemeralPreview` and `previewTaskTitle` are facts a window starts with
//!   ([`window_start`](super::window_start)).
//! - `platform`, `arch` and `webUtils.getPathForFile` belong to whoever opens the window.

use kangentic_core_link::Request;
use kangentic_shared_types::Number;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

mod table;

pub use table::*;

/// How a window makes a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallKind {
    /// It waits for the answer.
    Invoke,
    /// It goes on. There is no answer and no failure to hear of.
    Send,
    /// It stands still until the app has it, because it is closing.
    SendSync,
}

/// Something a screen asks the app for. Its name on the wire is `Request::NAME`.
pub trait Call: Request {
    /// The original's method: `tasks.move`.
    const METHOD: &'static str;
    const KIND: CallKind;
}

/// Something the app tells a window by itself.
pub trait Push: Serialize + DeserializeOwned + Send + 'static {
    /// The original's method, which a listener that fails is reported by: `tasks.onAutoMoved`.
    const METHOD: &'static str;
    const CHANNEL: &'static str;
}

/// A push for whoever has only its channel and its values, as the original's `webContents.send` takes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushShape {
    pub channel: &'static str,
    /// [`Push::METHOD`]
    pub method: &'static str,
    /// The fields of the push, in the order of the values.
    fields: &'static [&'static str],
}

impl PushShape {
    /// The push as JSON. A value that was not given is `null`, as a parameter without one is.
    #[must_use]
    pub fn params(&self, values: &[Value]) -> Value {
        let named = self.fields.iter().enumerate().map(|(index, field)| {
            let value = values.get(index).cloned().unwrap_or_default();
            (in_camel_case(field), value)
        });
        Value::Object(named.collect())
    }
}

/// The name that `serde` gives a field here.
fn in_camel_case(field: &str) -> String {
    let mut words = field.trim_start_matches("r#").split('_');
    let first = words.next().unwrap_or_default().to_owned();
    words.fold(first, |name, word| {
        let (initial, rest) = word.split_at(usize::from(!word.is_empty()));
        name + &initial.to_uppercase() + rest
    })
}

impl browser::OnAgentInput {
    /// What the window answers once the listener has run, even when it failed. It says that the pane has the
    /// focus.
    #[must_use]
    pub fn armed(&self) -> Option<own::AgentInputArmed> {
        let web_contents_id: Number = self.web_contents_id;
        self.active
            .then_some(own::AgentInputArmed { web_contents_id })
    }
}

macro_rules! messages {
    ($(
        $(#[doc = $about:literal])*
        pub mod $module:ident ($api:literal) {
            $(calls { $(
                $(#[doc = $call_doc:literal])*
                $kind:ident $call:ident $call_method:literal = $call_channel:ident
                    { $($call_field:ident: $call_type:ty),* $(,)? } -> $answer:ty;
            )* })?
            $(pushes { $(
                $(#[doc = $push_doc:literal])*
                $push:ident $push_method:literal = $push_channel:ident
                    { $($push_field:ident: $push_type:ty),* $(,)? };
            )* })?
        }
    )*) => {
        $(
            $(#[doc = $about])*
            #[doc = concat!("`", $api, "`")]
            pub mod $module {
                use super::*;

                $($(
                    #[doc = concat!("`", $api, ".", $call_method, "`")]
                    $(#[doc = $call_doc])*
                    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    pub struct $call { $(pub $call_field: $call_type),* }

                    impl kangentic_core_link::Request for $call {
                        const NAME: &'static str = ipc::$call_channel;
                        type Answer = $answer;
                    }

                    impl $crate::messages::Call for $call {
                        const METHOD: &'static str = concat!($api, ".", $call_method);
                        const KIND: $crate::messages::CallKind =
                            $crate::messages::CallKind::$kind;
                    }
                )*)?

                $($(
                    #[doc = concat!("`", $api, ".", $push_method, "`")]
                    $(#[doc = $push_doc])*
                    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    pub struct $push { $(pub $push_field: $push_type),* }

                    impl $crate::messages::Push for $push {
                        const METHOD: &'static str = concat!($api, ".", $push_method);
                        const CHANNEL: &'static str = ipc::$push_channel;
                    }
                )*)?
            }
        )*

        /// Every push there is.
        #[must_use]
        pub fn pushes() -> Vec<$crate::messages::PushShape> {
            use $crate::messages::Push;

            let mut pushes = Vec::new();
            $({
                $($(pushes.push($crate::messages::PushShape {
                    channel: <$module::$push as Push>::CHANNEL,
                    method: <$module::$push as Push>::METHOD,
                    fields: &[$(stringify!($push_field)),*],
                });)*)?
            })*
            pushes
        }

        /// Every message as it is written above, for the comparison with the original.
        #[cfg(test)]
        pub(super) fn written() -> Vec<super::tests::Written> {
            use kangentic_core_link::Request;
            use super::{Call, Push};

            let mut written = Vec::new();
            $({
                $($(written.push(super::tests::Written {
                    method: <$module::$call as Call>::METHOD,
                    kind: Some(<$module::$call as Call>::KIND),
                    channel: <$module::$call as Request>::NAME,
                    takes: &[$((stringify!($call_field), stringify!($call_type))),*],
                    gives: Some(stringify!($answer)),
                });)*)?
                $($(written.push(super::tests::Written {
                    method: <$module::$push as Push>::METHOD,
                    kind: None,
                    channel: <$module::$push as Push>::CHANNEL,
                    takes: &[$((stringify!($push_field), stringify!($push_type))),*],
                    gives: None,
                });)*)?
            })*
            written
        }
    };
}
use messages;

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use kangentic_port_fixtures::load;
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    /// One message as the table writes it. A field is its name and its type.
    pub(crate) struct Written {
        pub method: &'static str,
        pub kind: Option<CallKind>,
        pub channel: &'static str,
        pub takes: &'static [(&'static str, &'static str)],
        pub gives: Option<&'static str>,
    }

    fn written() -> HashMap<&'static str, Written> {
        let all = table::written();
        let count = all.len();
        let by_method: HashMap<_, _> = all.into_iter().map(|one| (one.method, one)).collect();
        assert_eq!(by_method.len(), count, "a method is written twice");
        by_method
    }

    /// The messages of a later version of the original that are not here yet.
    const NOT_HERE_YET: [&str; 2] = ["projectBoards.delete", "projects.onWorktreeFolderLeft"];

    /// [`recorded_of`] 0.74.0, and then what only a later version of the original has.
    fn recorded(name: &str) -> Vec<(String, Value)> {
        let mut newer = recorded_of(&format!("newer/{name}"));
        newer.retain(|(method, _)| !NOT_HERE_YET.contains(&method.as_str()));
        let mut all = recorded_of(name);
        all.extend(newer);
        all
    }

    /// What a recording holds for each method. `dev` is not in a release build.
    fn recorded_of(name: &str) -> Vec<(String, Value)> {
        #[derive(Deserialize)]
        struct Recording {
            cases: Vec<Recorded>,
        }
        #[derive(Deserialize)]
        struct Recorded {
            input: (String,),
            output: Value,
        }

        let file = format!("{}/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
        let recording: Recording =
            serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let cases = recording
            .cases
            .into_iter()
            .map(|case| (case.input.0, case.output));
        cases.collect()
    }

    #[test]
    fn has_a_message_for_everything_the_preload_sends_and_hears() {
        let mut left = written();
        left.retain(|method, _| !method.starts_with("own."));
        for (method, output) in recorded("preload-calls") {
            let one = left
                .remove(method.as_str())
                .unwrap_or_else(|| panic!("no {method}"));
            assert_eq!(one.channel, output["channel"], "{method}");
            assert_eq!(
                format!("{:?}", one.kind.unwrap()),
                output["kind"].as_str().unwrap(),
                "{method}"
            );
            // Where the original turns a missing value into `null`, both are `None` here.
            let bare = output["bare"].as_array().unwrap();
            for (given, (field, written)) in bare.iter().zip(one.takes) {
                assert!(
                    !given.is_null() || written.starts_with("Option"),
                    "{method} {field}"
                );
            }
        }
        for (method, output) in recorded("preload-pushes") {
            let one = left
                .remove(method.as_str())
                .unwrap_or_else(|| panic!("no {method}"));
            assert_eq!(one.kind, None, "{method}");
            assert_eq!(one.channel, output["channel"], "{method}");
        }
        let left: Vec<&str> = left.into_keys().collect();
        assert_eq!(left, [""; 0], "no version of the original has these");
    }

    /// A recorded type in Rust, or `None` for one that is written out in place, which has a name here.
    fn rust_type(recorded: &Value) -> Option<String> {
        if let Some(name) = recorded.as_str() {
            return Some(
                match name {
                    "string" => "String",
                    "number" => "Number",
                    "boolean" => "bool",
                    "void" => "()",
                    "unknown" => "Value",
                    "Uint8Array" | "ArrayBuffer" => "Bytes",
                    named => named,
                }
                .to_owned(),
            );
        }
        if let Some(item) = recorded.get("list") {
            return Some(format!("Vec<{}>", rust_type(item)?));
        }
        if let Some(value) = recorded.get("maybe") {
            return Some(format!("Option<{}>", rust_type(value)?));
        }
        if let Some(parts) = recorded.get("map") {
            return Some(format!(
                "IndexMap<{},{}>",
                rust_type(&parts[0])?,
                rust_type(&parts[1])?
            ));
        }
        (recorded["inline"] == "DeepPartial<AppConfig>").then(|| "ConfigPatch".to_owned())
    }

    #[test]
    fn takes_and_gives_what_the_original_declares() {
        #[derive(Deserialize)]
        struct Parameter {
            name: String,
            optional: bool,
            r#type: Value,
        }

        /// Where the type here says more than the original's.
        const DIFFERENT: [(&str, &str, &str); 4] = [
            // The main process always names one. The page of the original takes a request without it too.
            (
                "browser.onPaneOpenRequest",
                "purpose",
                "Option<BrowserPaneOpenPurpose>",
            ),
            // What a person types into a sign-in, which nothing may print.
            ("accounts.loginInput", "data", "Secret"),
            // A key of a JSON object is text, and this one is always a whole number.
            ("backlog.remapPriorities", "mapping", "IndexMap<i64,Number>"),
            // The preload fills in `manual`.
            (
                "updater.checkForUpdate",
                "reason",
                "UpdaterCheckForUpdateReason",
            ),
        ];

        /// What the desktop app answers since 0.74.0, where it answered nothing before.
        const ANSWERS_SINCE: [(&str, &str); 1] = [("updater.installUpdate", "UpdateInstallAnswer")];

        let written = written();
        let mut compared = 0;
        let mut named_here = 0;
        for (method, output) in recorded("preload-signatures") {
            let Some(one) = written.get(method.as_str()) else {
                continue;
            };
            let mut takes: Vec<Parameter> =
                serde_json::from_value(output["takes"].clone()).unwrap();
            if method.starts_with("popOut.")
                && takes.get(1).is_some_and(|second| second.name == "params")
            {
                takes.remove(0);
                takes[0] = Parameter {
                    name: "descriptor".to_owned(),
                    optional: false,
                    r#type: json!("PopOutDescriptor"),
                };
            }
            if method == "sessions.getScrollback" {
                // The preload adds the number and unwraps the answer. The handler takes a call without one too.
                assert_eq!(
                    one.takes,
                    [("session_id", "String"), ("request_id", "Option<u32>")]
                );
                assert_eq!(one.gives, Some("ScrollbackReply"));
                continue;
            }
            let names: Vec<_> = one
                .takes
                .iter()
                .map(|(name, _)| in_camel_case(name))
                .collect();
            assert_eq!(
                names,
                takes.iter().map(|one| one.name.clone()).collect::<Vec<_>>(),
                "{method}"
            );
            for (parameter, (_, written)) in takes.iter().zip(one.takes) {
                let written = written.replace(char::is_whitespace, "");
                let different = DIFFERENT
                    .iter()
                    .find(|(of, name, _)| *of == method && *name == parameter.name);
                if let Some((_, _, expected)) = different {
                    assert_eq!(written, *expected, "{method} {}", parameter.name);
                    continue;
                }
                match rust_type(&parameter.r#type) {
                    Some(named) if parameter.optional && !named.starts_with("Option<") => {
                        assert_eq!(
                            written,
                            format!("Option<{named}>"),
                            "{method} {}",
                            parameter.name
                        );
                        compared += 1;
                    }
                    Some(named) => {
                        assert_eq!(written, named, "{method} {}", parameter.name);
                        compared += 1;
                    }
                    None => {
                        assert_eq!(
                            parameter.optional,
                            written.starts_with("Option<"),
                            "{method}"
                        );
                        named_here += 1;
                    }
                }
            }
            if one.kind.is_some_and(|kind| kind != CallKind::Invoke) {
                assert_eq!(
                    (one.gives, &output["gives"]),
                    (Some("()"), &json!("void")),
                    "{method}"
                );
            } else if let Some((_, since)) = ANSWERS_SINCE.iter().find(|(of, _)| *of == method) {
                assert_eq!(
                    (one.gives, &output["gives"]),
                    (Some(*since), &json!("void")),
                    "{method}"
                );
            } else if let Some(gives) = one.gives {
                match rust_type(&output["gives"]) {
                    Some(named) => {
                        assert_eq!(gives.replace(char::is_whitespace, ""), named, "{method}");
                        compared += 1;
                    }
                    None => named_here += 1,
                }
            }
        }
        // So that a change in the recording's shape cannot turn this into a test of nothing.
        assert!(
            compared > 900 && named_here < 40,
            "{compared} compared, {named_here} named here"
        );
    }

    #[test]
    fn makes_a_push_of_its_channel_and_its_values() {
        let shapes = pushes();
        let mut channels: Vec<_> = shapes.iter().map(|shape| shape.channel).collect();
        channels.sort_unstable();
        channels.dedup();
        assert_eq!(channels.len(), shapes.len(), "a channel has two pushes");

        let shape = |channel| {
            shapes
                .iter()
                .find(|shape| shape.channel == channel)
                .unwrap()
        };
        let moved = shape(tasks::OnAutoMoved::CHANNEL);
        assert_eq!(moved.method, "tasks.onAutoMoved");
        let params = moved.params(&[json!("task-1"), json!("lane-2"), json!("Title")]);
        let read: tasks::OnAutoMoved = serde_json::from_value(params).unwrap();
        assert_eq!(
            (read.target_swimlane_id.as_str(), read.project_id),
            ("lane-2", None)
        );
        let changed = shape(projects::OnListChanged::CHANNEL).params(&[]);
        assert!(serde_json::from_value::<projects::OnListChanged>(changed).is_ok());
    }

    #[test]
    fn names_what_has_no_message() {
        let without: Vec<_> = recorded_of("preload-without-message")
            .into_iter()
            .map(|(method, _)| method)
            .collect();
        let expected = [
            "sessions.write",
            "sessions.onData",
            "sessions.ackData",
            "font.getAvailable",
            "popOut.getDescriptor",
            "popOut.warmKind",
            "analytics.errorReportingEnabled",
            "language.getBootLocale",
            "platform",
            "arch",
            "webUtils.getPathForFile",
            "dev.isEphemeralPreview",
            "dev.previewTaskTitle",
        ];
        assert_eq!(without, expected);
    }

    #[test]
    fn answers_an_agents_input_only_when_it_starts() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "preload-agent-input") {
            let pushed = browser::OnAgentInput {
                web_contents_id: case.argument(0),
                active: case.argument(1),
                reason: case.argument(2),
            };
            let sent: Vec<_> = pushed
                .armed()
                .into_iter()
                .map(|armed| {
                    json!({
                        "kind": format!("{:?}", own::AgentInputArmed::KIND),
                        "channel": own::AgentInputArmed::NAME,
                        "given": [armed.web_contents_id],
                    })
                })
                .collect();
            case.assert_returns(&json!({
                "heard": [pushed.web_contents_id, pushed.active, pushed.reason],
                "sent": sent,
            }));
        }
    }

    #[test]
    fn is_json_with_the_originals_names() {
        let moved = tasks::OnAutoMoved {
            task_id: "task-1".to_owned(),
            target_swimlane_id: "lane-2".to_owned(),
            task_title: "Title".to_owned(),
            project_id: None,
        };
        let text = serde_json::to_string(&moved).unwrap();
        assert_eq!(
            text,
            r#"{"taskId":"task-1","targetSwimlaneId":"lane-2","taskTitle":"Title","projectId":null}"#
        );
        assert_eq!(
            serde_json::from_str::<tasks::OnAutoMoved>(&text).unwrap(),
            moved
        );
    }
}
