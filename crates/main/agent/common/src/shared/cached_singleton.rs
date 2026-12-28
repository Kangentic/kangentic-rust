//! `cached-singleton.ts`: one value that is expensive to build, built once however many ask for it.
//!
//! It never goes stale by itself. [`CachedSingleton::invalidate`] and a forced refresh are the only ways out.

use std::future;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};

use crate::lock;

/// A build every caller can wait for.
pub type SharedBuild<T, E> = Shared<BoxFuture<'static, Result<T, E>>>;

struct State<T, E> {
    cache: Option<T>,
    in_flight: Option<SharedBuild<T, E>>,
    /// Goes up when a build stops being the current one, so that one that ends late is not kept.
    build_sequence: u64,
}

impl<T, E> State<T, E> {
    fn supersede(&mut self, value: Option<T>) {
        self.cache = value;
        self.in_flight = None;
        self.build_sequence += 1;
    }
}

/// `CachedSingleton<T>`
pub struct CachedSingleton<T, E> {
    state: Arc<Mutex<State<T, E>>>,
}

impl<T, E> Default for CachedSingleton<T, E> {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                cache: None,
                in_flight: None,
                build_sequence: 0,
            })),
        }
    }
}

impl<T, E> CachedSingleton<T, E>
where
    T: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    /// `createCachedSingleton()`
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `get(builder, forceRefresh)`: the kept value, the build under way, or a new one. The build goes on when
    /// every caller stops waiting, as a promise does, so this has to be called inside a tokio runtime.
    pub fn get<Build>(
        &self,
        builder: impl FnOnce() -> Build + Send + 'static,
        force_refresh: bool,
    ) -> SharedBuild<T, E>
    where
        Build: Future<Output = Result<T, E>> + Send + 'static,
    {
        let mut state = lock(&self.state);
        if force_refresh {
            state.supersede(None);
        }
        if let Some(value) = &state.cache {
            return future::ready(Ok(value.clone())).boxed().shared();
        }
        if let Some(build) = &state.in_flight {
            return build.clone();
        }
        let this_build = state.build_sequence;
        let shared_state = Arc::clone(&self.state);
        let build = async move {
            let result = builder().await;
            let mut state = lock(&shared_state);
            if state.build_sequence == this_build {
                state.in_flight = None;
                state.cache = result.as_ref().ok().cloned();
            }
            result
        }
        .boxed()
        .shared();
        state.in_flight = Some(build.clone());
        drop(state);
        tokio::spawn(build.clone());
        build
    }

    /// `invalidate()`: forget the value and the build under way.
    pub fn invalidate(&self) {
        lock(&self.state).supersede(None);
    }

    /// `replace(value)`: keep a value that was built elsewhere.
    pub fn replace(&self, value: T) {
        lock(&self.state).supersede(Some(value));
    }
}

/// The cases of `tests/unit/cached-singleton.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use tokio::sync::oneshot;

    type Cache = CachedSingleton<&'static str, &'static str>;

    #[derive(Clone, Default)]
    struct Builds(Arc<AtomicU32>);

    impl Builds {
        fn count(&self) -> u32 {
            self.0.load(Ordering::SeqCst)
        }

        fn now(
            &self,
            result: Result<&'static str, &'static str>,
        ) -> impl FnOnce() -> future::Ready<Result<&'static str, &'static str>> + Send + 'static
        {
            let builds = self.clone();
            move || {
                builds.0.fetch_add(1, Ordering::SeqCst);
                future::ready(result)
            }
        }

        /// A build that ends when the returned sender is used.
        fn later(
            &self,
            value: &'static str,
        ) -> (
            oneshot::Sender<()>,
            impl FnOnce() -> BoxFuture<'static, Result<&'static str, &'static str>> + Send + 'static,
        ) {
            let (release, gate) = oneshot::channel();
            let builds = self.clone();
            let builder = move || {
                builds.0.fetch_add(1, Ordering::SeqCst);
                async move {
                    gate.await.unwrap();
                    Ok(value)
                }
                .boxed()
            };
            (release, builder)
        }
    }

    #[tokio::test]
    async fn builds_once_and_keeps_the_value() {
        let (cache, builds) = (Cache::new(), Builds::default());
        assert_eq!(cache.get(builds.now(Ok("a")), false).await, Ok("a"));
        assert_eq!(cache.get(builds.now(Ok("b")), false).await, Ok("a"));
        assert_eq!(builds.count(), 1);
    }

    #[tokio::test]
    async fn gives_callers_at_the_same_time_one_build() {
        let (cache, builds) = (Cache::new(), Builds::default());
        let (release, builder) = builds.later("value");
        let first = cache.get(builder, false);
        let second = cache.get(builds.now(Ok("other")), false);
        release.send(()).unwrap();
        assert_eq!((first.await, second.await), (Ok("value"), Ok("value")));
        assert_eq!(builds.count(), 1);
    }

    #[tokio::test]
    async fn builds_again_after_invalidate_and_on_a_forced_refresh() {
        let (cache, builds) = (Cache::new(), Builds::default());
        assert_eq!(cache.get(builds.now(Ok("1")), false).await, Ok("1"));
        cache.invalidate();
        assert_eq!(cache.get(builds.now(Ok("2")), false).await, Ok("2"));
        assert_eq!(cache.get(builds.now(Ok("3")), true).await, Ok("3"));
        assert_eq!(cache.get(builds.now(Ok("4")), false).await, Ok("3"));
    }

    #[tokio::test]
    async fn does_not_keep_a_failure() {
        let (cache, builds) = (Cache::new(), Builds::default());
        assert_eq!(
            cache.get(builds.now(Err("failed")), false).await,
            Err("failed")
        );
        assert_eq!(cache.get(builds.now(Ok("7")), false).await, Ok("7"));
    }

    #[tokio::test]
    async fn keeps_the_forced_build_when_the_older_one_ends_later() {
        let (cache, builds) = (Cache::new(), Builds::default());
        let (release_stale, stale) = builds.later("stale");
        let first = cache.get(stale, false);
        let second = cache.get(builds.now(Ok("fresh")), true);
        assert_eq!(second.await, Ok("fresh"));
        release_stale.send(()).unwrap();
        assert_eq!(first.await, Ok("stale"));
        assert_eq!(cache.get(builds.now(Ok("other")), false).await, Ok("fresh"));
    }

    #[tokio::test]
    async fn keeps_a_replaced_value_over_a_slow_build_whose_caller_still_gets_its_own() {
        let (cache, builds) = (Cache::new(), Builds::default());
        let (release, slow) = builds.later("slow");
        let slow_call = cache.get(slow, false);
        cache.replace("installed");
        release.send(()).unwrap();
        assert_eq!(slow_call.await, Ok("slow"));
        assert_eq!(
            cache.get(builds.now(Ok("later")), false).await,
            Ok("installed")
        );
    }

    #[tokio::test]
    async fn does_not_keep_a_build_that_was_invalidated() {
        let (cache, builds) = (Cache::new(), Builds::default());
        let (release, cold) = builds.later("cold");
        let cold_call = cache.get(cold, false);
        cache.invalidate();
        release.send(()).unwrap();
        assert_eq!(cold_call.await, Ok("cold"));
        assert_eq!(cache.get(builds.now(Ok("fresh")), false).await, Ok("fresh"));
    }

    #[tokio::test]
    async fn finishes_a_build_nobody_waits_for() {
        let (cache, builds) = (Cache::new(), Builds::default());
        let (release, builder) = builds.later("value");
        drop(cache.get(builder, false));
        release.send(()).unwrap();
        while lock(&cache.state).in_flight.is_some() {
            tokio::task::yield_now().await;
        }
        assert_eq!(cache.get(builds.now(Ok("other")), false).await, Ok("value"));
    }
}
