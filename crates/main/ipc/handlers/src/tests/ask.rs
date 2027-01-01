//! Asks a message as a window does, through what `register_all` connected to it. A recording that goes this way fails
//! when a message reaches the wrong handler, or its parameters arrive swapped.

use futures_util::future::LocalBoxFuture;
use kangentic_core_link::Request;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use kangentic_shared_types::ipc;
use serde_json::{Map, Value, json};

use super::bench::Values;
use super::board::sender;
use crate::app::Failure;
use crate::register_all::messages::{Answering, Answers};

/// Messages for which a recording also has a value with a part missing, which no window can send.
const ALSO_INCOMPLETE: &[&str] = &[
    ipc::BROWSER_CAPTURE_SEND,
    ipc::BROWSER_ANNOTATIONS_SAVE,
    ipc::BROWSER_COMMAND_TERMINAL_STATE_SET,
];

/// What a message answers, as JSON.
pub(super) type Said = LocalBoxFuture<'static, Result<Value, Failure>>;

/// The handler of one message.
pub(super) struct One {
    name: String,
    page: u32,
    params: Value,
    /// Whether something is connected to the name.
    has_handler: bool,
    /// Nothing for parameters that the message refuses.
    reply: Option<Said>,
}

impl Answers for One {
    fn answer<R: Request>(
        &mut self,
        handler: impl Fn(SenderPage, R) -> Answering<R::Answer> + 'static,
    ) {
        if R::NAME != self.name {
            return;
        }
        self.has_handler = true;
        let asked = match serde_json::from_value::<R>(self.params.clone()) {
            Ok(asked) => asked,
            // Loud, or a wrong name of a parameter would send the recording past the message without a word.
            Err(error)
                if error.to_string().contains("missing field")
                    && !ALSO_INCOMPLETE.contains(&R::NAME) =>
            {
                panic!("{} does not read {}: {error}", R::NAME, self.params)
            }
            // A number for an id, for one. The original checks it in the handler, and here the message refuses it.
            Err(_) => return,
        };
        let page = sender(Some(self.page)).unwrap();
        let answer = handler(page, asked);
        self.reply = Some(Box::pin(async move { Ok(json!(answer.await?)) }) as Said);
    }
}

/// Sends the message `name`. Nothing for values that no window can send.
///
/// # Panics
/// When `register` connects no handler to the name, or a parameter is not there.
pub(super) fn ask(
    register: impl FnOnce(&mut One),
    page: u32,
    name: &str,
    params: Value,
) -> Option<Said> {
    let mut one = One {
        name: name.to_owned(),
        page,
        params,
        has_handler: false,
        reply: None,
    };
    register(&mut one);
    assert!(one.has_handler, "no handler for {name}");
    one.reply
}

/// The parameters of a message, from the values of a recording: each name with the place of its value.
pub(super) fn named(values: &Values<'_>, names: &[(&str, usize)]) -> Value {
    let members = names
        .iter()
        .map(|(name, place)| ((*name).to_owned(), values.get::<Value>(*place)));
    Value::Object(members.collect::<Map<_, _>>())
}
