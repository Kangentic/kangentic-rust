//! `refused-sign-ins.ts`: which saved sign-ins a server turned down.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// `SavedSignIn`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSignIn {
    /// The server.
    pub site: String,
    /// When the user saved it, which tells a new sign-in from the refused one.
    pub saved_at: String,
}

/// `RefusedSignIns`
#[derive(Debug, Default)]
pub struct RefusedSignIns {
    /// When the refused sign-in of each server was saved.
    refused: Mutex<HashMap<String, String>>,
}

impl RefusedSignIns {
    fn refused(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.refused.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Learns from the status of an answer. `None` is an answer without a failure.
    pub fn note_answer(&self, sign_in: &SavedSignIn, status: Option<u16>) {
        match status {
            Some(401) => {
                self.refused()
                    .insert(sign_in.site.clone(), sign_in.saved_at.clone());
            }
            // The server was busy or down, which says nothing about the sign-in.
            Some(408 | 429 | 500..) => {}
            _ => {
                self.refused().remove(&sign_in.site);
            }
        }
    }

    /// Whether the server turned down this very sign-in.
    #[must_use]
    pub fn was_refused(&self, sign_in: &SavedSignIn) -> bool {
        self.refused().get(&sign_in.site) == Some(&sign_in.saved_at)
    }

    /// Forgets them all.
    pub fn clear(&self) {
        self.refused().clear();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn matches_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "refused-sign-ins") {
            let refused = RefusedSignIns::default();
            let sign_in = |event: &Value| SavedSignIn {
                site: event[1].as_str().unwrap().to_owned(),
                saved_at: event[2].as_str().unwrap().to_owned(),
            };
            let mut answers = Vec::new();
            for event in case.argument::<Vec<Value>>(0) {
                match event[0].as_str().unwrap() {
                    "note" => {
                        let status = event[3]
                            .as_u64()
                            .map(|status| u16::try_from(status).unwrap());
                        refused.note_answer(&sign_in(&event), status);
                    }
                    "clear" => refused.clear(),
                    _ => answers.push(refused.was_refused(&sign_in(&event))),
                }
            }
            case.assert_returns(&answers);
        }
    }
}
