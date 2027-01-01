//! When a sound plays, and when it does not.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AppConfig, NotificationConfig, NotificationEventKey, NotificationSound,
};
use kangentic_ui_app::main_window::event_sound_player::*;
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::page::{Clock, Spawn};
use serde_json::{Value, json};

use crate::board_fakes::{Background, FakeClock, Requests, failure};
use crate::check;

type Step = Vec<Value>;
type Log = Rc<RefCell<Vec<Value>>>;
type Listener = Rc<dyn Fn()>;
type Timer = (usize, i64, Box<dyn FnOnce()>);

struct Speaker {
    settings: NotificationConfig,
    clock: FakeClock,
    background: Background,
    reads: Requests<Result<Option<Vec<u8>>, CaughtError>>,
    timers: Rc<RefCell<Vec<Timer>>>,
    last_timer: Cell<usize>,
    players: RefCell<Vec<Rc<Player>>>,
    log: Log,
}

struct Player {
    number: usize,
    log: Log,
    on_over: Listener,
    is_stopped: Cell<bool>,
    starts: Requests<Result<(), CaughtError>>,
}

impl OpenSound for Player {
    fn play(&self) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.log.borrow_mut().push(json!(["play"]));
        self.starts.ask()
    }
    fn stop(&self) {
        assert!(!self.is_stopped.replace(true));
        self.log.borrow_mut().push(json!(["stop", self.number]));
        self.starts.answer(0, Err(failure("stopped")));
    }
}

impl Clock for Speaker {
    fn now(&self) -> i64 {
        self.clock.now()
    }
}

impl Spawn for Speaker {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.background.spawn(work);
    }
}

impl SoundHost for Speaker {
    fn notifications(&self) -> NotificationConfig {
        self.settings.clone()
    }
    fn read_sound(
        &self,
        event: NotificationEventKey,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<u8>>, CaughtError>> {
        self.log.borrow_mut().push(json!(["read", event]));
        self.reads.ask()
    }
    fn open(&self, source: SoundSource, on_over: Listener) -> Rc<dyn OpenSound> {
        let shown = match source {
            SoundSource::BuiltIn(sound) => json!(sound),
            SoundSource::Custom(bytes) => json!(bytes),
        };
        self.log.borrow_mut().push(json!(["open", shown]));
        let player = Rc::new(Player {
            number: self.players.borrow().len(),
            log: Rc::clone(&self.log),
            on_over,
            is_stopped: Cell::default(),
            starts: Requests::default(),
        });
        self.players.borrow_mut().push(Rc::clone(&player));
        player
    }
    fn after(&self, milliseconds: u64, work: Box<dyn FnOnce()>) -> Registration {
        let id = self.last_timer.get();
        self.last_timer.set(id + 1);
        let at = self.now() + i64::try_from(milliseconds).unwrap();
        self.timers.borrow_mut().push((id, at, work));
        let timers = Rc::downgrade(&self.timers);
        Registration::new(move || {
            if let Some(timers) = timers.upgrade() {
                timers.borrow_mut().retain(|(timer, ..)| *timer != id);
            }
        })
    }
}

/// The app's default settings, with the ones a case gives.
fn notifications(given: Value) -> NotificationConfig {
    let mut settings = json!(AppConfig::default().notifications);
    for (key, value) in given.as_object().unwrap().clone() {
        match value.as_object() {
            Some(entries) => settings[key]
                .as_object_mut()
                .unwrap()
                .extend(entries.clone()),
            None => settings[key] = value,
        }
    }
    serde_json::from_value(settings).unwrap()
}

fn sound_player(settings: Value) -> (Rc<Speaker>, EventSoundPlayer<Speaker>) {
    let speaker = Rc::new(Speaker {
        settings: notifications(settings),
        clock: FakeClock::default(),
        background: Background::default(),
        reads: Requests::default(),
        timers: Rc::default(),
        last_timer: Cell::default(),
        players: RefCell::default(),
        log: Rc::default(),
    });
    let player = EventSoundPlayer::new(Rc::clone(&speaker));
    (speaker, player)
}

#[test]
fn event_sounds() {
    check("event-sounds", |case| {
        let (speaker, player) = sound_player(case.argument(1));
        let mut steps: Vec<Step> = case.argument(0);
        steps.push(vec![json!("event"), json!("onAgentIdle")]);
        steps.push(vec![json!("advance"), json!(20_000)]);
        let mut seen = Vec::new();
        for step in &steps {
            let event = || serde_json::from_value(step[1].clone()).unwrap();
            match step[0].as_str().unwrap() {
                "event" => player.play_event_sound(event()),
                "preview" => {
                    let sound: NotificationSound = serde_json::from_value(step[2].clone()).unwrap();
                    player.preview_event_sound(event(), sound);
                }
                "advance" => {
                    let now = speaker.clock.0.get() + step[1].as_i64().unwrap();
                    speaker.clock.0.set(now);
                    let mut timers = speaker.timers.borrow_mut();
                    let due: Vec<Timer> = timers.extract_if(.., |(_, at, _)| *at <= now).collect();
                    drop(timers);
                    due.into_iter().for_each(|(.., work)| work());
                }
                "read" if speaker.reads.count() > 0 => {
                    let answer = match step[1].as_str() {
                        Some(error) => Err(failure(error)),
                        None => Ok(serde_json::from_value(step[1].clone()).unwrap()),
                    };
                    speaker.reads.answer(0, answer);
                    speaker.reads.forget_first();
                }
                "started" => {
                    if let Some(last) = speaker.players.borrow().last() {
                        let answer = step[1].as_str().map_or(Ok(()), |error| Err(failure(error)));
                        last.starts.answer(0, answer);
                    }
                }
                "over" => {
                    let last = speaker.players.borrow().last().cloned();
                    // A page tells a stopped sound's end to nobody.
                    if let Some(last) = last.filter(|last| !last.is_stopped.get()) {
                        (last.on_over)();
                    }
                }
                _ => {}
            }
            speaker.background.run();
            seen.push(speaker.log.take());
        }
        let players = speaker.players.borrow();
        let open = players.iter().filter(|player| !player.is_stopped.get());
        json!([seen, open.count()])
    });
    check("notification-config-now", |case| {
        sound_player(case.argument(0)).1.notification_config_now()
    });
    check("sound-gate", |case| {
        let window = case.raw_argument(0).and_then(Value::as_i64);
        let gate = window.map_or_else(SoundGate::default, SoundGate::new);
        let steps: Vec<(NotificationEventKey, i64, bool)> = case.argument(1);
        let answers = steps
            .into_iter()
            .map(|(event, now, is_playing)| gate.may_play(event, now, is_playing));
        answers.collect::<Vec<_>>()
    });
}

#[test]
fn a_dropped_player_ends_its_timer() {
    let (speaker, player) = sound_player(json!({}));
    player.preview_event_sound(NotificationEventKey::OnAgentIdle, NotificationSound::Chime);
    speaker.background.run();
    assert_eq!(speaker.timers.borrow().len(), 1);
    drop(player);
    speaker.players.borrow()[0].starts.answer(0, Ok(()));
    speaker.background.run();
    assert!(speaker.timers.borrow().is_empty());
}
