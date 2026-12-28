//! The port's half of `node scripts/port-speed.mjs core-link`. Both ends of the link run in this one process,
//! so the numbers hold the work of both, as the original's hold that of its two processes.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a measuring program")]

use std::sync::Arc;

use kangentic_core_link::{
    Follower, Request, Role, Services, SharedState, Topic, Update, Window, claim,
};
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::Task;
use kangentic_speed_kit::{Counted, Speed};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tokio::sync::Mutex;

#[global_allocator]
static COUNTED: Counted = Counted;

/// The tasks of a board, which its owner sends without copying them.
#[derive(Clone)]
struct Board(Arc<Vec<Task>>);

impl Serialize for Board {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Board {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(|tasks| Self(Arc::new(tasks)))
    }
}

#[derive(Serialize, Deserialize)]
struct Small {
    id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Known {
    id: String,
    is_known: bool,
}

impl Request for Small {
    const NAME: &'static str = "small";
    type Answer = Known;
}

#[derive(Serialize, Deserialize)]
struct Tasks;

impl Request for Tasks {
    const NAME: &'static str = "tasks";
    type Answer = Board;
}

struct Pushed;

impl Topic for Pushed {
    const NAME: &'static str = "pushed";
    type State = ();
    type Change = Board;
}

async fn told(follower: &Mutex<Follower<Pushed>>) -> usize {
    match follower.lock().await.next().await.unwrap() {
        Update::Change { change, .. } => change.0.len(),
        Update::Whole { .. } => panic!("the whole state came first"),
    }
}

fn main() {
    let speed = Speed::start();
    let tasks: Board = serde_json::from_str(&speed.read("tasks.json")).unwrap();
    let one = Board(Arc::new(vec![tasks.0[7].clone()]));
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();

    let state = Arc::new(SharedState::<Pushed>::new(()));
    let mut services = Services::new();
    services
        .answer(|_, Small { id }| async { Ok(Known { id, is_known: true }) })
        .unwrap();
    let answer = tasks.clone();
    services
        .answer(move |_, Tasks| {
            let answer = answer.clone();
            async { Ok(answer) }
        })
        .unwrap();
    services.share(Arc::clone(&state)).unwrap();
    let window = runtime.block_on(async {
        let claim = claim(&guard, Role::Core).unwrap();
        tokio::spawn(claim.serve(services, std::future::pending()));
        Window::connect(&guard, Role::Core).await.unwrap()
    });
    let follower = runtime.block_on(async {
        let mut follower = window.follow::<Pushed>().await.unwrap();
        assert!(matches!(
            follower.next().await.unwrap(),
            Update::Whole { .. }
        ));
        Mutex::new(follower)
    });

    let id = || "task-7".to_owned();
    speed.case(
        "ask a small question",
        || {
            runtime
                .block_on(window.request(&Small { id: id() }))
                .unwrap()
        },
        |known| serde_json::to_string(known).unwrap().len().to_string(),
    );
    speed.case(
        "ask for 2,000 tasks",
        || runtime.block_on(window.request(&Tasks)).unwrap(),
        |tasks| serde_json::to_string(tasks).unwrap().len().to_string(),
    );
    let push = |tasks: &Board| {
        state.change(|()| (vec![tasks.clone()], ()));
        runtime.block_on(told(&follower))
    };
    speed.case("tell a window of one task", || push(&one), usize::to_string);
    speed.case(
        "tell a window of 2,000 tasks",
        || push(&tasks),
        usize::to_string,
    );
}
