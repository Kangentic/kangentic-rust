//! The microphone, as mono samples at 16 kHz: `audio/audio-capture.ts` and `audio/pcm-worklet.js`.
//!
//! The browser runs the sound through a script on its audio thread, and loads that script as JavaScript. So it
//! stays JavaScript: `pcm-worklet.js` beside this file is the original's, letter for letter.

use js_sys::{Array, ArrayBuffer, Error, Uint8Array};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::Bytes;
use kangentic_ui_stores::Subscription;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AudioContext, AudioContextOptions, AudioWorkletNode, Blob, BlobPropertyBag, MediaStream,
    MediaStreamConstraints, MediaStreamTrack, MediaTrackConstraints, MessageEvent, Url,
};

use crate::window::Answer;

const WORKLET: &str = include_str!("pcm-worklet.js");
const WORKLET_PROCESSOR_NAME: &str = "pcm-downsampler";
const SAMPLE_RATE: f32 = 16_000.0;

/// What records.
pub trait Microphone {
    /// Opens the microphone, and calls `on_frame` with every 20 ms of sound until what the answer holds is
    /// dropped. A sample is two bytes, the low one first. It is started by the call, not by the first poll.
    fn start(&self, on_frame: Box<dyn Fn(Bytes)>) -> Answer<Subscription>;
}

/// The real one.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserMicrophone;

impl Microphone for BrowserMicrophone {
    fn start(&self, on_frame: Box<dyn Fn(Bytes)>) -> Answer<Subscription> {
        let opening = open_microphone();
        Box::pin(async move {
            record(opening, on_frame)
                .await
                .map_err(|error| caught(&error))
        })
    }
}

fn caught(thrown: &JsValue) -> CaughtError {
    let Some(error) = thrown.dyn_ref::<Error>() else {
        return CaughtError {
            message: thrown.as_string().unwrap_or_default(),
            ..CaughtError::default()
        };
    };
    CaughtError {
        name: Some(error.name().into()),
        message: error.message().into(),
        ..CaughtError::default()
    }
}

fn open_microphone() -> Result<JsFuture, JsValue> {
    let window = web_sys::window().ok_or(JsValue::NULL)?;
    let sound = MediaTrackConstraints::new();
    sound.set_channel_count(&1.into());
    sound.set_echo_cancellation(&true.into());
    sound.set_noise_suppression(&true.into());
    sound.set_auto_gain_control(&true.into());
    let constraints = MediaStreamConstraints::new();
    constraints.set_audio(&sound);
    let devices = window.navigator().media_devices()?;
    Ok(devices
        .get_user_media_with_constraints(&constraints)?
        .into())
}

fn stop_tracks(stream: &MediaStream) {
    for track in stream.get_tracks() {
        track.unchecked_into::<MediaStreamTrack>().stop();
    }
}

async fn load_worklet(context: &AudioContext) -> Result<(), JsValue> {
    let kind = BlobPropertyBag::new();
    kind.set_type("application/javascript");
    let source = Blob::new_with_str_sequence_and_options(&Array::of1(&WORKLET.into()), &kind)?;
    let url = Url::create_object_url_with_blob(&source)?;
    let loaded = match context.audio_worklet()?.add_module(&url) {
        Ok(loading) => JsFuture::from(loading).await.map(drop),
        Err(error) => Err(error),
    };
    Url::revoke_object_url(&url)?;
    loaded
}

/// Kept from the original: only a script that does not load closes the microphone again. When a later part
/// fails, it stays open.
async fn record(
    opening: Result<JsFuture, JsValue>,
    on_frame: Box<dyn Fn(Bytes)>,
) -> Result<Subscription, JsValue> {
    let stream: MediaStream = opening?.await?.unchecked_into();
    // The script makes 16 kHz of it when the computer gives another rate.
    let options = AudioContextOptions::new();
    options.set_sample_rate(SAMPLE_RATE);
    let context = AudioContext::new_with_context_options(&options)?;
    if let Err(error) = load_worklet(&context).await {
        stop_tracks(&stream);
        JsFuture::from(context.close()?).await?;
        return Err(error);
    }
    let source = context.create_media_stream_source(&stream)?;
    let worklet = AudioWorkletNode::new(&context, WORKLET_PROCESSOR_NAME)?;
    let port = worklet.port()?;
    let hears = Closure::<dyn Fn(MessageEvent)>::new(move |event: MessageEvent| {
        let frame = event.data().unchecked_into::<ArrayBuffer>();
        on_frame(Bytes(Uint8Array::new(&frame).to_vec()));
    });
    port.set_onmessage(Some(hears.as_ref().unchecked_ref()));
    // The script writes no sound, so the speakers stay silent. Without them at the end, the browser would not
    // run it.
    source.connect_with_audio_node(&worklet)?;
    worklet.connect_with_audio_node(&context.destination())?;
    Ok(Subscription::new(move || {
        port.set_onmessage(None);
        // Fails only when it is not connected any more.
        let _ = source.disconnect().and_then(|()| worklet.disconnect());
        stop_tracks(&stream);
        // Nobody waits until it is closed.
        let _ = context.close();
        drop(hears);
    }))
}
