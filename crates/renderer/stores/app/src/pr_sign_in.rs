//! Which pull requests need a sign-in first: `pr-sign-in-store.ts`.

use indexmap::IndexMap;

use crate::handle::{after_this_moment, handle, state};
use crate::window::{Answer, Window};
use crate::{ById, Running, Shared};

/// How many links one question holds.
pub const PR_SIGN_IN_ASK_LIMIT: usize = 500;

/// What the pull request sign-ins need besides [`Window`].
pub trait PrSignInWindow: Window {
    /// `git.prSignInsMissing`: the service to sign in to, for each link that needs one.
    fn missing_pr_sign_ins(&self, pr_urls: &[String]) -> Answer<IndexMap<String, Option<String>>>;
}

state! {
    /// What is known about each pull request's sign-in, by its link.
    PrSignInState,
    /// The parts of [`PrSignInState`].
    PrSignInField {
        /// The service to sign in to, or `None` when nothing is missing.
        missing_by_url: ById<Option<String>> = MissingByUrl "missingByUrl",
        /// Links that go out together with the next question.
        pending_urls: Shared<Vec<String>> = PendingUrls "pendingUrls",
        /// The question each link waits for.
        ask_in_flight: ById<u64> = AskInFlight "askInFlight",
        ask_count: u64 = AskCount "askCount",
    }
}

handle! {
    /// The sign-ins pull requests need.
    PrSignIns: PrSignInState, PrSignInField, PrSignInWindow, ()
}

impl PrSignIns {
    /// Asks about a link nobody asked about before. All links of one moment go out in one question.
    pub fn request(&self, pr_url: &str) {
        let state = self.get();
        if pr_url.is_empty()
            || state.missing_by_url.contains_key(pr_url)
            || state.ask_in_flight.contains_key(pr_url)
            || state.pending_urls.iter().any(|pending| pending == pr_url)
        {
            return;
        }
        self.set(|state| {
            state
                .pending_urls
                .change(|urls| urls.push(pr_url.to_owned()))
        });
        if !state.pending_urls.is_empty() {
            return;
        }
        let this = self.clone();
        self.window().spawn(Box::pin(async move {
            after_this_moment().await;
            let batch = this.get().pending_urls.to_vec();
            this.set(|state| state.pending_urls = Shared::default());
            drop(this.ask(batch));
        }));
    }

    /// Asks about a link again, unless a question about it is under way.
    pub fn recheck(&self, pr_url: &str) {
        if !pr_url.is_empty() && !self.get().ask_in_flight.contains_key(pr_url) {
            drop(self.ask(vec![pr_url.to_owned()]));
        }
    }

    /// Asks about every known link again.
    pub fn load_sign_ins(&self) -> Running<()> {
        self.ask(self.get().missing_by_url.keys().cloned().collect())
    }

    fn ask(&self, pr_urls: Vec<String>) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            if pr_urls.is_empty() {
                return;
            }
            let ask = this.get().ask_count + 1;
            this.set(|state| {
                state.ask_count = ask;
                state.ask_in_flight.change(|in_flight| {
                    in_flight.extend(pr_urls.iter().map(|url| (url.clone(), ask)))
                });
            });
            let batches: Vec<Running<()>> = pr_urls
                .chunks(PR_SIGN_IN_ASK_LIMIT)
                .map(|batch| this.ask_batch(batch.to_vec(), ask))
                .collect();
            for batch in batches {
                batch.await;
            }
        })
    }

    fn ask_batch(&self, batch: Vec<String>, ask: u64) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let answers = this.window().missing_pr_sign_ins(&batch).await;
            if let Err(error) = &answers {
                this.window().report_failure("pr-sign-in", "load", error);
            }
            this.set(|state| state.take_answers(&batch, ask, answers.ok()));
        })
    }
}

impl PrSignInState {
    /// Takes the answers for the links that no newer question took over.
    fn take_answers(
        &mut self,
        batch: &[String],
        ask: u64,
        answers: Option<IndexMap<String, Option<String>>>,
    ) {
        let ours: Vec<&String> = batch
            .iter()
            .filter(|url| self.ask_in_flight.get(*url) == Some(&ask))
            .collect();
        if ours.is_empty() {
            return;
        }
        self.ask_in_flight.change(|in_flight| {
            for url in &ours {
                in_flight.shift_remove(*url);
            }
        });
        let Some(mut answers) = answers else { return };
        let changed: Vec<(String, Option<String>)> = ours
            .into_iter()
            .map(|url| (url.clone(), answers.shift_remove(url).flatten()))
            .filter(|(url, missing)| self.missing_by_url.get(url) != Some(missing))
            .collect();
        if !changed.is_empty() {
            self.missing_by_url
                .change(|missing| missing.extend(changed));
        }
    }
}
