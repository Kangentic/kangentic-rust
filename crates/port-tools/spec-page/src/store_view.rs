//! One store of the page, as a spec sees it: a state to read, fields to write and actions to call by name.
//!
//! A value from a spec comes as JSON. The port's types read it, so a value they refuse is told by name and never
//! counted as something the port does wrong.

use std::collections::VecDeque;
use std::rc::Rc;

use futures_util::future::{FutureExt as _, LocalBoxFuture};
use kangentic_devtools_screens::renderer::store_state::StateValue;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_stores::{Running, State, Store, Subscription};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// The key a function of the spec has in the JSON, with its place in [`Arguments::functions`].
pub const FUNCTION: &str = "__function";

/// Why the page could not do what the spec asked for. Its text starts with `rig:`, which files the case under the
/// rig and not under the port.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RigError {
    #[error("rig: {store} has no {member}")]
    NoMember { store: &'static str, member: String },
    #[error("rig: {store}.{member} is an action, and the port's screens call their own")]
    ReplacesAction { store: &'static str, member: String },
    #[error("rig: {store}.{member} got a value the port's types refuse: {reason}")]
    Refused {
        store: &'static str,
        member: String,
        reason: String,
    },
    #[error("rig: {store} could not be read: {reason}")]
    Unreadable { store: &'static str, reason: String },
}

/// What an action gives back.
pub enum Answer {
    Nothing,
    Now(Value),
    /// A promise. `None` in it is `undefined`.
    Later(LocalBoxFuture<'static, Result<Option<Value>, CaughtError>>),
}

/// The value as JSON. The types of the stores all have one.
fn json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or_default()
}

impl Answer {
    pub fn now(value: &impl Serialize) -> Self {
        Self::Now(json(value))
    }

    /// Work that cannot fail, and that nobody gets anything from.
    pub fn ends<T: 'static>(running: Running<T>) -> Self {
        Self::Later(running.map(|_| Ok(None)).boxed_local())
    }

    /// Work that cannot fail.
    pub fn gives<T: Serialize + 'static>(running: Running<T>) -> Self {
        Self::Later(running.map(|value| Ok(Some(json(&value)))).boxed_local())
    }

    /// Work that can fail, and that nobody gets anything from.
    pub fn may_fail<T: 'static>(running: Running<Result<T, CaughtError>>) -> Self {
        Self::Later(running.map(|ended| ended.map(|_| None)).boxed_local())
    }

    /// Work that can fail.
    pub fn may_give<T: Serialize + 'static>(running: Running<Result<T, CaughtError>>) -> Self {
        Self::Later(
            running
                .map(|ended| ended.map(|value| Some(json(&value))))
                .boxed_local(),
        )
    }
}

/// A function of the spec, with what it is called with and what it gives back.
pub type SpecFunction = Rc<dyn Fn(&[Value]) -> Value>;

/// What the spec gave an action, in order. One that is missing is `null`.
#[derive(Default)]
pub struct Arguments {
    pub values: VecDeque<Value>,
    pub functions: Vec<SpecFunction>,
}

impl Arguments {
    /// # Errors
    /// When the value is not one of the port's type.
    pub fn take<T: DeserializeOwned>(&mut self) -> Result<T, serde_json::Error> {
        serde_json::from_value(self.values.pop_front().unwrap_or_default())
    }

    /// The function of the spec that stands at `value`.
    #[must_use]
    pub fn function(&self, value: &Value) -> Option<SpecFunction> {
        let place = usize::try_from(value.get(FUNCTION)?.as_u64()?).ok()?;
        self.functions.get(place).cloned()
    }
}

/// Writes one field. `false` when there is none of this name.
pub type WriteField<S> = fn(&mut S, &str, Value) -> Result<bool, serde_json::Error>;
/// Calls one action. `None` when there is none of this name.
pub type CallAction<H> = fn(&H, &str, &mut Arguments) -> Result<Option<Answer>, serde_json::Error>;
type ReadStore = Box<dyn Fn() -> Result<StateValue, String>>;
/// Hears the names of the fields that changed.
pub type HearFields = Box<dyn Fn(&[&'static str])>;

/// The fields a spec may write, by the names they have in the original.
#[macro_export]
macro_rules! fields {
    ($state:ty { $($text:literal => $field:ident,)* }) => {{
        fn write(state: &mut $state, name: &str, value: serde_json::Value) -> Result<bool, serde_json::Error> {
            // A store no spec writes to has no field here.
            let _ = (&*state, &value);
            match name {
                $($text => {
                    state.$field = serde_json::from_value(value)?;
                    Ok(true)
                })*
                _ => Ok(false),
            }
        }
        write as $crate::store_view::WriteField<$state>
    }};
}

/// The actions a spec may call, by the names they have in the original.
#[macro_export]
macro_rules! actions {
    (|$handle:ident: $kind:ty, $rest:ident| {
        $($text:literal($($argument:ident: $type:ty),*) => $body:expr,)*
    }) => {{
        fn call(
            $handle: &$kind,
            name: &str,
            $rest: &mut $crate::store_view::Arguments,
        ) -> Result<Option<$crate::store_view::Answer>, serde_json::Error> {
            match name {
                $($text => {
                    $(let $argument: $type = $rest.take()?;)*
                    Ok(Some($body))
                })*
                _ => Ok(None),
            }
        }
        (&[$($text),*] as &'static [&'static str], call as $crate::store_view::CallAction<$kind>)
    }};
}

/// A store without the types of its state and its handle.
pub trait StoreView {
    fn name(&self) -> &'static str;
    fn actions(&self) -> &'static [&'static str];
    /// # Errors
    /// When the state has no JSON.
    fn read(&self) -> Result<StateValue, RigError>;
    /// Writes these fields in one change.
    ///
    /// # Errors
    /// When a name is no field a spec may write, or a value is not one of the port's type. Then nothing changed.
    fn write(&self, part: Map<String, Value>) -> Result<(), RigError>;
    /// # Errors
    /// When there is no such action, or an argument is not one of the port's type.
    fn call(&self, action: &str, arguments: Arguments) -> Result<Answer, RigError>;
    /// Tells the names of the fields that changed, until what comes back is dropped.
    fn subscribe(&self, listener: HearFields) -> Subscription;
}

/// A store of the page with its actions.
pub struct View<S: State, H> {
    pub name: &'static str,
    pub store: Store<S>,
    pub handle: H,
    pub read: ReadStore,
    pub field_name: fn(S::Field) -> &'static str,
    pub write: WriteField<S>,
    pub actions: (&'static [&'static str], CallAction<H>),
}

impl<S: State, H> StoreView for View<S, H> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn actions(&self) -> &'static [&'static str] {
        self.actions.0
    }

    fn read(&self) -> Result<StateValue, RigError> {
        let store = self.name;
        (self.read)().map_err(|reason| RigError::Unreadable { store, reason })
    }

    fn write(&self, part: Map<String, Value>) -> Result<(), RigError> {
        let store = self.name;
        let mut next = S::clone(&self.store.get());
        for (member, value) in part {
            // Actions are functions, and a function comes as an object with one key.
            if value.get(FUNCTION).is_some() {
                return Err(RigError::ReplacesAction { store, member });
            }
            match (self.write)(&mut next, &member, value) {
                Ok(true) => {}
                Ok(false) => return Err(RigError::NoMember { store, member }),
                Err(error) => {
                    let reason = error.to_string();
                    return Err(RigError::Refused {
                        store,
                        member,
                        reason,
                    });
                }
            }
        }
        self.store.set(|state| *state = next);
        Ok(())
    }

    fn call(&self, action: &str, mut arguments: Arguments) -> Result<Answer, RigError> {
        let store = self.name;
        let member = action.to_owned();
        match (self.actions.1)(&self.handle, action, &mut arguments) {
            Ok(Some(answer)) => Ok(answer),
            Ok(None) => Err(RigError::NoMember { store, member }),
            Err(error) => Err(RigError::Refused {
                store,
                member,
                reason: error.to_string(),
            }),
        }
    }

    fn subscribe(&self, listener: HearFields) -> Subscription {
        let field_name = self.field_name;
        self.store.subscribe(move |_, changed| {
            let names: Vec<&'static str> = changed.iter().map(|field| field_name(*field)).collect();
            listener(&names);
        })
    }
}
