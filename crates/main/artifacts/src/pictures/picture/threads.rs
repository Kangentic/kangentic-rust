//! Runs the work on a picture on a thread of its own, one HEIC and one bitmap at a time.

use std::sync::Arc;
use std::time::Duration;

use kangentic_analytics::analytics::run_state::Tags;
use kangentic_diagnostics::crashes::crash_capture::PICTURE_THREAD_NAME;
use tokio::sync::{Mutex, oneshot};

use super::decode::{
    BitmapShape, DecodedPicture, HeifDecoder, PictureError, PictureLimits, Stop, bitmap_picture,
    encode_png, picture_to_png,
};

/// How long an HEIC can take.
pub const PICTURE_THREAD_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a bitmap can take. The caller has another way to a PNG, so it does not wait long.
pub const ENCODE_TIMEOUT: Duration = Duration::from_secs(5);

/// What a thread is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureJob {
    /// An HEIC file, or the pixels of `bitmap`.
    pub bytes: Vec<u8>,
    pub bitmap: Option<BitmapShape>,
}

/// What a thread does. [`PictureWorker`] in the app.
pub trait PictureWork: Send + Sync {
    fn run(&self, job: PictureJob, stop: &Stop) -> Result<DecodedPicture, PictureError>;
}

/// Makes the PNG.
pub struct PictureWorker {
    pub decoder: Arc<dyn HeifDecoder>,
}

impl PictureWork for PictureWorker {
    fn run(&self, job: PictureJob, stop: &Stop) -> Result<DecodedPicture, PictureError> {
        let Some(shape) = job.bitmap else {
            return picture_to_png(
                self.decoder.as_ref(),
                &job.bytes,
                PictureLimits::default(),
                stop,
            );
        };
        Ok(DecodedPicture {
            png: encode_png(&bitmap_picture(job.bytes, shape)?)?,
            width: shape.width,
            height: shape.height,
        })
    }
}

/// Why a thread gave no PNG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PictureThreadError {
    /// `PictureFileError`: the file is at fault, and not the app.
    #[error("The picture could not be read.")]
    Unreadable,
    #[error("The picture thread did not answer (timeout).")]
    Timeout,
    #[error("The picture thread did not answer (crash).")]
    Crash,
    #[error("The picture thread did not answer (failed).")]
    Failed,
    /// The original passes on what `new Worker` throws, which has no tags.
    #[error("The picture thread did not start.")]
    NotStarted,
}

impl PictureThreadError {
    /// `pictureThreadTags(error)`: the tags for its report. Every failure of the work is a plain `Error` in the
    /// original too.
    #[must_use]
    pub fn tags(self) -> Tags {
        let tags: &[(&str, &str)] = match self {
            Self::Unreadable | Self::NotStarted => &[],
            Self::Timeout => &[("thread_outcome", "timeout")],
            Self::Crash => &[("thread_outcome", "crash")],
            Self::Failed => &[("thread_outcome", "failed"), ("thread_error", "Error")],
        };
        let tags = tags.iter();
        tags.map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }
}

/// Work that waits for the piece before it.
struct Line {
    turn: Arc<Mutex<()>>,
    timeout: Duration,
}

impl Line {
    fn new(timeout: Duration) -> Self {
        Self {
            turn: Arc::default(),
            timeout,
        }
    }

    /// The time runs from the start of the thread, and not from the call. A thread that started keeps its turn
    /// also when the answer is dropped.
    ///
    /// The original ends a thread that takes too long. A thread of Rust cannot be ended from outside. It is told
    /// to stop and left alone, so an HEIC that hangs in the decoder keeps its thread until the app ends.
    async fn run(
        &self,
        work: &Arc<dyn PictureWork>,
        job: PictureJob,
    ) -> Result<DecodedPicture, PictureThreadError> {
        let turn = Arc::clone(&self.turn).lock_owned().await;
        let timeout = self.timeout;
        let (stop, work) = (Stop::default(), Arc::clone(work));
        let (answer, answered) = oneshot::channel();
        let stopped = stop.clone();
        // Not a task of the runtime, which waits for its blocking work before it ends.
        let thread = std::thread::Builder::new().name(PICTURE_THREAD_NAME.to_owned());
        let started = thread.spawn(move || {
            // Nobody may be waiting any more.
            let _ = answer.send(work.run(job, &stopped));
        });
        if started.is_err() {
            return Err(PictureThreadError::NotStarted);
        }
        let finished = tokio::spawn(async move {
            let _turn = turn;
            match tokio::time::timeout(timeout, answered).await {
                Ok(Ok(Ok(picture))) => Ok(picture),
                Ok(Ok(Err(PictureError::File(_)))) => Err(PictureThreadError::Unreadable),
                Ok(Ok(Err(_))) => Err(PictureThreadError::Failed),
                Ok(Err(_)) => Err(PictureThreadError::Crash),
                Err(_) => {
                    stop.stop();
                    Err(PictureThreadError::Timeout)
                }
            }
        });
        finished.await.unwrap_or(Err(PictureThreadError::Crash))
    }
}

/// `createPictureThreads(startThread, timeouts)`. The app makes one and shares it.
pub struct PictureThreads {
    work: Arc<dyn PictureWork>,
    decodes: Line,
    encodes: Line,
}

impl PictureThreads {
    /// [`PICTURE_THREAD_TIMEOUT`] and [`ENCODE_TIMEOUT`] in the app.
    #[must_use]
    pub fn new(
        work: Arc<dyn PictureWork>,
        decode_timeout: Duration,
        encode_timeout: Duration,
    ) -> Self {
        Self {
            work,
            decodes: Line::new(decode_timeout),
            encodes: Line::new(encode_timeout),
        }
    }

    /// `decodePictureInThread(bytes)`: a PNG of an HEIC file.
    pub async fn decode(&self, bytes: Vec<u8>) -> Result<DecodedPicture, PictureThreadError> {
        let job = PictureJob {
            bytes,
            bitmap: None,
        };
        self.decodes.run(&self.work, job).await
    }

    /// `encodeBitmapInThread(bitmap, shape)`: a PNG of a bitmap of the window.
    pub async fn encode(
        &self,
        bitmap: Vec<u8>,
        shape: BitmapShape,
    ) -> Result<Vec<u8>, PictureThreadError> {
        let job = PictureJob {
            bytes: bitmap,
            bitmap: Some(shape),
        };
        Ok(self.encodes.run(&self.work, job).await?.png)
    }
}
