//! Plays the sound of a notification.
//!
//! Only the main window plays one, so a sound is never heard twice. An event that comes again at once is
//! dropped, and a sound never starts over one that still plays.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::notifications::{
    BUILT_IN_SOUNDS, EVENT_SOUND_MAX_MS, effective_notification_config, resolve_event_sound,
};
use kangentic_shared_types::{
    NotificationConfig, NotificationEventKey, NotificationSound, OrUnknown,
};

use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::page::{Clock, Spawn};

/// How long the same event stays silent after its sound, in milliseconds.
const REPEAT_WINDOW_MS: i64 = 1500;

/// Whether an event's sound may start now.
#[derive(Debug)]
pub struct SoundGate {
    window_ms: i64,
    last_played_at: RefCell<HashMap<NotificationEventKey, i64>>,
}

impl Default for SoundGate {
    fn default() -> Self {
        Self::new(REPEAT_WINDOW_MS)
    }
}

impl SoundGate {
    #[must_use]
    pub fn new(window_ms: i64) -> Self {
        Self {
            window_ms,
            last_played_at: RefCell::default(),
        }
    }

    /// Answers for the event, and remembers the time only of one that may play.
    pub fn may_play(&self, event: NotificationEventKey, now: i64, is_playing: bool) -> bool {
        let mut last_played_at = self.last_played_at.borrow_mut();
        let last = last_played_at.get(&event);
        if is_playing || last.is_some_and(|last| now - last < self.window_ms) {
            return false;
        }
        last_played_at.insert(event, now);
        true
    }
}

/// Where a sound comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundSource {
    /// One the app comes with, in `src/renderer/assets/sounds/`.
    BuiltIn(NotificationSound),
    /// The bytes of the user's own file.
    Custom(Vec<u8>),
}

/// A sound the page has open. Dropping it lets go of its bytes.
pub trait OpenSound {
    /// Starts it. It fails for a file the page cannot play, and when it is stopped first.
    fn play(&self) -> LocalBoxFuture<'static, Result<(), CaughtError>>;
    /// Stops it for good. Its end is not told after this.
    fn stop(&self);
}

/// What playing needs from the window.
pub trait SoundHost: Clock + Spawn {
    /// The saved settings, before Mute.
    fn notifications(&self) -> NotificationConfig;
    /// The bytes of the event's own file, or `None` when it is gone. Main reads it.
    fn read_sound(
        &self,
        event: NotificationEventKey,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<u8>>, CaughtError>>;
    /// Opens a sound. `on_over` tells its end, or that it broke.
    fn open(&self, source: SoundSource, on_over: Rc<dyn Fn()>) -> Rc<dyn OpenSound>;
    /// Runs `work` once after this many milliseconds. Dropping the registration cancels it.
    fn after(&self, milliseconds: u64, work: Box<dyn FnOnce()>) -> Registration;
}

/// The window's sounds.
pub struct EventSoundPlayer<Host>(Rc<Inner<Host>>);

struct Inner<Host> {
    host: Rc<Host>,
    gate: SoundGate,
    playing: RefCell<Option<Playing>>,
    /// The number of the last play. A play that still reads its file gives way to a newer one.
    latest_play: Cell<u64>,
}

struct Playing {
    play: u64,
    sound: Rc<dyn OpenSound>,
    _cut_off: Registration,
}

impl<Host> fmt::Debug for EventSoundPlayer<Host> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("EventSoundPlayer")
    }
}

impl<Host> Inner<Host> {
    /// Ends this play, unless it has ended.
    fn finish(&self, play: u64) {
        let ended = self
            .playing
            .borrow_mut()
            .take_if(|playing| playing.play == play);
        if let Some(ended) = ended {
            ended.sound.stop();
        }
    }
}

impl<Host: SoundHost + 'static> EventSoundPlayer<Host> {
    #[must_use]
    pub fn new(host: Rc<Host>) -> Self {
        Self(Rc::new(Inner {
            host,
            gate: SoundGate::default(),
            playing: RefCell::default(),
            latest_play: Cell::default(),
        }))
    }

    /// The notification settings in force. Everything in the window that decides on a notice reads these.
    #[must_use]
    pub fn notification_config_now(&self) -> NotificationConfig {
        effective_notification_config(&self.0.host.notifications())
    }

    /// Plays an event's sound. The system plays its own with a desktop notification, so there is nothing to
    /// play for that choice here.
    pub fn play_event_sound(&self, event: NotificationEventKey) {
        let sound = resolve_event_sound(&self.notification_config_now(), event);
        let is_silent = |sound: &OrUnknown<NotificationSound>| {
            *sound == NotificationSound::Off || *sound == NotificationSound::System
        };
        if sound.as_ref().is_some_and(is_silent) {
            return;
        }
        let is_playing = self.0.playing.borrow().is_some();
        if self.0.gate.may_play(event, self.0.host.now(), is_playing) {
            self.play_safely(event, sound);
        }
    }

    /// Plays a sound for the picker's Play. It is always heard, and takes the place of what plays.
    pub fn preview_event_sound(&self, event: NotificationEventKey, sound: NotificationSound) {
        let playing = self.0.playing.borrow().as_ref().map(|playing| playing.play);
        if let Some(playing) = playing {
            self.0.finish(playing);
        }
        self.play_safely(event, Some(sound.into()));
    }

    /// A sound this version does not know plays nothing, and still counts as a play, as in the original.
    fn play_safely(
        &self,
        event: NotificationEventKey,
        sound: Option<OrUnknown<NotificationSound>>,
    ) {
        let play = self.0.latest_play.get() + 1;
        self.0.latest_play.set(play);
        let inner = Rc::clone(&self.0);
        let work = async move {
            if let Err(error) = inner.play(play, event, sound).await {
                tracing::warn!("[NOTIFICATION] could not play a sound: {}", error.message);
            }
        };
        self.0.host.spawn(work.boxed_local());
    }
}

impl<Host: SoundHost + 'static> Inner<Host> {
    async fn play(
        self: Rc<Self>,
        play: u64,
        event: NotificationEventKey,
        sound: Option<OrUnknown<NotificationSound>>,
    ) -> Result<(), CaughtError> {
        let source = match sound {
            Some(OrUnknown::Known(sound)) if BUILT_IN_SOUNDS.contains(&sound) => {
                Some(SoundSource::BuiltIn(sound))
            }
            Some(OrUnknown::Known(NotificationSound::Custom)) => {
                self.host.read_sound(event).await?.map(SoundSource::Custom)
            }
            _ => None,
        };
        let Some(source) = source.filter(|_| play == self.latest_play.get()) else {
            return Ok(());
        };
        let finish = || {
            let player = Rc::downgrade(&self);
            move || {
                if let Some(player) = player.upgrade() {
                    player.finish(play);
                }
            }
        };
        let sound = self.host.open(source, Rc::new(finish()));
        let cut_off = self.host.after(EVENT_SOUND_MAX_MS, Box::new(finish()));
        self.playing.replace(Some(Playing {
            play,
            sound: Rc::clone(&sound),
            _cut_off: cut_off,
        }));
        let started = sound.play().await;
        if started.is_err() {
            // The page tells no end for a sound that never started.
            self.finish(play);
        }
        started
    }
}
