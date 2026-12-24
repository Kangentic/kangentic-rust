//! Every store a scenario can act on, under its name in the recordings.

use std::rc::Rc;

use kangentic_ui_stores::agent_drive::AgentDriveState;
use kangentic_ui_stores::announcements::{Announcements, AnnouncementsState};
use kangentic_ui_stores::leftover_processes::{LeftoverProcesses, LeftoverProcessesState};
use kangentic_ui_stores::mobile::{Mobile, MobileState};
use kangentic_ui_stores::pop_out::{PopOutState, PopOuts};
use kangentic_ui_stores::pr_sign_in::{PrSignInState, PrSignIns};
use kangentic_ui_stores::updater::{Updater, UpdaterState};
use kangentic_ui_stores::{State, Store};
use serde_json::{Map, Value};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, Shown, fields};
use crate::small_stores;

/// Lists the stores once: how the stage holds each, and how its changes are written.
macro_rules! stage {
    ($($name:ident $text:literal: $kind:ty, $state:ty, $shown:expr;)+) => {
        pub struct Stage {
            $(pub $name: $kind,)+
        }

        /// The states of one moment.
        pub struct Moment {
            $($name: Rc<$state>,)+
        }

        impl Stage {
            pub fn now(&self) -> Moment {
                Moment { $($name: self.$name.get(),)+ }
            }

            pub fn changes_since(&self, before: &Moment, part: &mut Map<String, Value>) {
                $({
                    let now = self.$name.get();
                    let changed = now.changes_since(&before.$name);
                    let names: Vec<_> = changed.into_iter().map(|field| field.as_str()).collect();
                    if !names.is_empty() {
                        let shown: Shown<$state> = $shown;
                        part.insert($text.to_owned(), fields(&*now, &*before.$name, &names, &shown));
                    }
                })+
            }

            /// Every field of every store, as `start-state` has them.
            pub fn everything(&self) -> Value {
                let mut everything = Map::new();
                $({
                    let now = self.$name.get();
                    let written = serde_json::to_value(&*now).unwrap();
                    let names: Vec<&str> = written.as_object().unwrap().keys().map(String::as_str).collect();
                    let shown: Shown<$state> = $shown;
                    everything.insert($text.to_owned(), fields(&*now, &<$state>::default(), &names, &shown));
                })+
                everything.into()
            }
        }
    };
}

fn ordered<S>(ordered: &'static [&'static str]) -> Shown<S> {
    Shown { ordered, rows: None }
}

stage! {
    agent_drive "agentDrive": Store<AgentDriveState>, AgentDriveState, ordered(&["driveReasons", "userInterrupts"]);
    announcements "announcements": Announcements, AnnouncementsState, ordered(&[]);
    leftover_processes "leftoverProcesses": LeftoverProcesses, LeftoverProcessesState,
        ordered(&["reports", "reportToasts", "stopStates"]);
    mobile "mobile": Mobile, MobileState, ordered(&[]);
    pop_out "popOut": PopOuts, PopOutState, ordered(&[]);
    pr_sign_in "prSignIn": PrSignIns, PrSignInState, ordered(&["missingByUrl", "askInFlight"]);
    updater "updater": Updater, UpdaterState, ordered(&[]);
}

/// Puts what a scenario starts with in the fields of a state, by their names in the original.
macro_rules! started {
    ($start:expr, $state:ty; $($field:ident $name:literal),* $(,)?) => {{
        #[allow(unused_mut, reason = "most stores always start empty")]
        let mut state = <$state>::default();
        for (name, value) in $start.as_object().into_iter().flatten() {
            match name.as_str() {
                $($name => state.$field = crate::play::read(value.clone()),)*
                _ => panic!("nothing fills {name}"),
            }
        }
        Store::new(state)
    }};
}

impl Stage {
    pub fn new(window: &Rc<FakeWindow>, start: &Value) -> Self {
        Self {
            agent_drive: Store::default(),
            announcements: Announcements::new(Store::default(), window.clone()),
            leftover_processes: LeftoverProcesses::new(Store::default(), window.clone()),
            mobile: Mobile::new(Store::default(), window.clone()),
            pop_out: PopOuts::new(Store::default(), window.clone()),
            pr_sign_in: PrSignIns::new(
                started!(start["prSignIn"], PrSignInState; missing_by_url "missingByUrl"),
                window.clone(),
            ),
            updater: Updater::new(Store::default(), window.clone()),
        }
    }

    pub fn act(&self, name: &str, arguments: &Arguments) -> Gave {
        small_stores::act(self, name, arguments).unwrap_or_else(|| panic!("no action {name}"))
    }
}
