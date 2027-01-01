//! The PNG of a picture. The tests with no recording have the values of `artifact-pictures.test.ts`.

use std::fmt::Write as _;
use std::io::Cursor;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_artifacts::pictures::picture::{
    BitmapOrder, BitmapShape, DecodedPicture, HeifDecoder, HeifImage, PictureError, PictureJob,
    PictureLimits, PictureThreadError, PictureThreads, PictureWork, PictureWorker, RgbaPicture,
    Stop, bitmap_picture, decode_heic, encode_png, fitted_size, is_heic, picture_to_png,
    png_that_fits, scale_down,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::load;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct HexPicture {
    width: u32,
    height: u32,
    pixels: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").unwrap();
        text
    })
}

impl HexPicture {
    fn bytes(&self) -> Vec<u8> {
        let digits = self.pixels.as_bytes().chunks(2);
        digits
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    fn picture(&self) -> RgbaPicture {
        RgbaPicture {
            width: self.width,
            height: self.height,
            rgba: self.bytes(),
        }
    }

    fn of(picture: &RgbaPicture) -> Self {
        Self {
            width: picture.width,
            height: picture.height,
            pixels: hex(&picture.rgba),
        }
    }
}

fn limits(max_edge: u32, max_png_bytes: u64) -> PictureLimits {
    PictureLimits {
        max_edge,
        max_png_bytes,
        ..PictureLimits::default()
    }
}

/// The pixels a reader of PNG files gets, as four bytes each.
fn read_png(png: &[u8]) -> RgbaPicture {
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let rgba = match info.color_type {
        png::ColorType::Rgb => pixels
            .chunks(3)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect(),
        _ => pixels,
    };
    RgbaPicture {
        width: info.width,
        height: info.height,
        rgba,
    }
}

/// The header and the filtered rows, which are what the original's PNG holds too.
fn chunks_of(png: &[u8]) -> (String, String) {
    let (mut header, mut data, mut offset) = (String::new(), Vec::new(), 8);
    while offset < png.len() {
        let length = u32::from_be_bytes(png[offset..offset + 4].try_into().unwrap()) as usize;
        let body = &png[offset + 8..offset + 8 + length];
        match &png[offset + 4..offset + 8] {
            b"IHDR" => header = hex(body),
            b"IDAT" => data.extend_from_slice(body),
            _ => {}
        }
        offset += 12 + length;
    }
    let rows = miniz_oxide::inflate::decompress_to_vec_zlib(&data).unwrap();
    (header, hex(&rows))
}

#[test]
fn a_picture_is_fitted_to_its_longest_edge() {
    for case in load("picture-fitted-size") {
        let (width, height) = fitted_size(case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&json!({ "width": width, "height": height }));
    }
}

#[test]
fn a_smaller_picture_has_the_averages() {
    for case in load("picture-scale-down") {
        let picture = case.argument::<HexPicture>(0).picture();
        let scaled = scale_down(
            &picture,
            case.argument(1),
            case.argument(2),
            &Stop::default(),
        )
        .unwrap();
        case.assert_returns(&HexPicture::of(&scaled));
    }
}

#[test]
fn a_bitmap_gets_its_colors_back() {
    for case in load("picture-bitmap") {
        let HexPicture { width, height, .. } = case.argument(0);
        let order = match case.argument::<String>(1).as_str() {
            "bgra" => BitmapOrder::Bgra,
            _ => BitmapOrder::Rgba,
        };
        let shape = BitmapShape {
            width,
            height,
            order,
        };
        let picture = bitmap_picture(case.argument::<HexPicture>(0).bytes(), shape);
        case.assert_result(&picture.map(|picture| HexPicture::of(&picture)));
    }
}

#[test]
fn a_png_has_the_rows_of_the_original() {
    for case in load("picture-png") {
        let picture = case.argument::<HexPicture>(0).picture();
        let png = encode_png(&picture).unwrap();
        let (header, rows) = chunks_of(&png);
        case.assert_returns(&json!({ "header": header, "rows": rows }));
        assert_eq!(read_png(&png), picture);
    }
}

#[test]
fn a_png_is_made_to_fit() {
    for case in load("picture-png-that-fits") {
        let picture = case.argument::<HexPicture>(0).picture();
        let limits = limits(case.argument(1), case.argument(2));
        let fitted = png_that_fits(&picture, limits, &Stop::default());
        case.assert_result(&fitted.map(|DecodedPicture { png, width, height }| {
            let (header, rows) = chunks_of(&png);
            json!({ "width": width, "height": height, "header": header, "rows": rows })
        }));
    }
}

/// Pixels with no pattern, as the original's test makes them.
fn noise(edge: u32) -> RgbaPicture {
    let mut state = 0x9e37_79b9_u32;
    let rgba = (0..edge * edge * 4).map(|index| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        if index % 4 == 3 {
            255
        } else {
            state.to_le_bytes()[0]
        }
    });
    RgbaPicture {
        width: edge,
        height: edge,
        rgba: rgba.collect(),
    }
}

#[test]
fn a_png_that_is_too_large_shrinks_until_it_fits() {
    let noise = noise(600);
    let limit = encode_png(&noise).unwrap().len() as u64 * 6 / 10;
    let fitted = png_that_fits(&noise, limits(4096, limit), &Stop::default()).unwrap();
    assert_eq!((fitted.width, fitted.height), (420, 420));
    assert!(fitted.png.len() as u64 <= limit);
    let whole = encode_png(&noise).unwrap().len() as u64;
    let edge_with = |limit: u64| {
        let fitted = png_that_fits(&noise, limits(4096, limit), &Stop::default());
        fitted.unwrap().width
    };
    assert_eq!(edge_with(whole), 600);
    assert!(edge_with(whole - 1) < 600);
    let never = png_that_fits(&noise, limits(4096, 10), &Stop::default());
    assert_eq!(never, Err(PictureError::DoesNotFit));
    let stop = Stop::default();
    stop.stop();
    assert_eq!(
        png_that_fits(&noise, limits(4096, limit), &stop),
        Err(PictureError::Stopped)
    );
}

struct FakeImage(u32, u32, Option<Vec<u8>>);

impl HeifImage for FakeImage {
    fn width(&self) -> u32 {
        self.0
    }

    fn height(&self) -> u32 {
        self.1
    }

    fn pixels(&self) -> Option<Vec<u8>> {
        self.2.clone()
    }
}

/// Answers by the byte after `ftyp`.
struct FakeDecoder;

impl HeifDecoder for FakeDecoder {
    fn images<'a>(&self, bytes: &'a [u8]) -> Option<Vec<Box<dyn HeifImage + 'a>>> {
        let red = |width: u32| [255, 0, 0, 255].repeat(width as usize * 2);
        let image = match bytes[8] {
            b'n' => return None,
            b'0' => return Some(Vec::new()),
            b'z' => FakeImage(0, 2, Some(Vec::new())),
            b'l' => FakeImage(8000, 8001, None),
            b'e' => FakeImage(8000, 8000, None),
            b'd' => FakeImage(2, 2, None),
            _ => FakeImage(3, 2, Some(red(3))),
        };
        Some(vec![
            Box::new(image),
            Box::new(FakeImage(9, 2, Some(red(9)))),
        ])
    }
}

#[test]
fn an_heic_that_cannot_be_drawn_says_why() {
    let decode = |file: &[u8]| decode_heic(&FakeDecoder, file, PictureLimits::default());
    let told = |file: &[u8]| decode(file).unwrap_err();
    let file = PictureError::File;
    assert_eq!(told(b"no ftyp box here"), file("The file is not an HEIC."));
    assert_eq!(told(b"\0\0\0\x18ftyphei"), file("The file is not an HEIC."));
    assert_eq!(
        told(b"\0\0\0\x18ftypnone"),
        file("The HEIC could not be read.")
    );
    assert_eq!(
        told(b"\0\0\0\x18ftyp0000"),
        file("The HEIC holds no image.")
    );
    assert_eq!(
        told(b"\0\0\0\x18ftypzero"),
        file("The picture has no size.")
    );
    assert_eq!(
        told(b"\0\0\0\x18ftyplong"),
        file("The picture has more pixels than are drawn.")
    );
    // The second has as many pixels as are drawn, and not one more.
    for damaged in [b"\0\0\0\x18ftypdead", b"\0\0\0\x18ftypedge"] {
        assert_eq!(told(damaged), file("The HEIC image could not be decoded."));
    }
    // The first image, and not the wider one after it.
    let (limits, stop) = (PictureLimits::default(), Stop::default());
    let png = picture_to_png(&FakeDecoder, b"\0\0\0\x18ftypheic", limits, &stop).unwrap();
    assert_eq!((png.width, png.height), (3, 2));
    assert_eq!(read_png(&png.png).rgba, [255, 0, 0, 255].repeat(6));
}

#[test]
fn knows_an_heic_by_its_name() {
    assert!(is_heic(".heic") && is_heic(".heif"));
    assert!(!is_heic(".tiff") && !is_heic("heic"));
}

const BITMAP: BitmapShape = BitmapShape {
    width: 1,
    height: 1,
    order: BitmapOrder::Bgra,
};

type Answer = Result<DecodedPicture, PictureError>;

/// Hands each job to the test, and waits for its answer. With no answer it panics.
struct Handed(Mutex<Sender<(PictureJob, Stop, Sender<Answer>)>>);

impl PictureWork for Handed {
    fn run(&self, job: PictureJob, stop: &Stop) -> Answer {
        let (answer, answered) = channel();
        self.0
            .lock()
            .unwrap()
            .send((job, stop.clone(), answer))
            .unwrap();
        answered.recv().unwrap()
    }
}

type Jobs = Receiver<(PictureJob, Stop, Sender<Answer>)>;

fn threads(decode: Duration, encode: Duration) -> (Arc<PictureThreads>, Jobs) {
    let (sender, jobs) = channel();
    let work = Arc::new(Handed(Mutex::new(sender)));
    (Arc::new(PictureThreads::new(work, decode, encode)), jobs)
}

const LONG: Duration = Duration::from_secs(60);

fn picture(byte: u8) -> DecodedPicture {
    DecodedPicture {
        png: vec![byte],
        width: 4,
        height: 5,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_way_a_thread_fails_has_its_error() {
    let (threads, jobs) = threads(LONG, LONG);
    let decode = |bytes: &'static [u8]| {
        let threads = Arc::clone(&threads);
        tokio::spawn(async move { threads.decode(bytes.to_vec()).await })
    };
    let done = decode(b"heic bytes");
    let (job, _, answer) = jobs.recv_timeout(LONG).unwrap();
    assert_eq!(
        (job.bytes.as_slice(), job.bitmap),
        (b"heic bytes".as_slice(), None)
    );
    answer.send(Ok(picture(1))).unwrap();
    assert_eq!(done.await.unwrap(), Ok(picture(1)));
    for (sent, expected) in [
        (
            PictureError::File("damaged"),
            PictureThreadError::Unreadable,
        ),
        (PictureError::DoesNotFit, PictureThreadError::Failed),
    ] {
        let failed = decode(b"a");
        jobs.recv_timeout(LONG).unwrap().2.send(Err(sent)).unwrap();
        assert_eq!(failed.await.unwrap(), Err(expected));
    }
    let crashed = decode(b"b");
    drop(jobs.recv_timeout(LONG).unwrap());
    assert_eq!(crashed.await.unwrap(), Err(PictureThreadError::Crash));
}

#[test]
fn an_error_of_a_thread_has_tags_for_its_report() {
    let tags = |error: PictureThreadError| -> Value { json!(error.tags()) };
    assert_eq!(tags(PictureThreadError::Unreadable), json!({}));
    assert_eq!(tags(PictureThreadError::NotStarted), json!({}));
    assert_eq!(
        tags(PictureThreadError::Timeout),
        json!({ "thread_outcome": "timeout" })
    );
    assert_eq!(
        tags(PictureThreadError::Crash),
        json!({ "thread_outcome": "crash" })
    );
    let failed = json!({ "thread_outcome": "failed", "thread_error": "Error" });
    assert_eq!(tags(PictureThreadError::Failed), failed);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_heic_and_one_bitmap_run_at_a_time() {
    let (threads, jobs) = threads(LONG, LONG);
    let spawn_decode = |byte: u8| {
        let threads = Arc::clone(&threads);
        tokio::spawn(async move { threads.decode(vec![byte]).await })
    };
    let first = spawn_decode(1);
    let first_job = jobs.recv_timeout(LONG).unwrap();
    let second = spawn_decode(2);
    let encoder = Arc::clone(&threads);
    let encoding = tokio::spawn(async move { encoder.encode(vec![1, 2, 3, 255], BITMAP).await });
    let (job, _, answer) = jobs.recv_timeout(LONG).unwrap();
    assert_eq!((job.bytes, job.bitmap), (vec![1, 2, 3, 255], Some(BITMAP)));
    answer.send(Ok(picture(8))).unwrap();
    assert_eq!(encoding.await.unwrap(), Ok(vec![8]));
    assert!(jobs.recv_timeout(Duration::from_millis(50)).is_err());
    first_job.2.send(Ok(picture(1))).unwrap();
    assert_eq!(first.await.unwrap(), Ok(picture(1)));
    let (job, _, answer) = jobs.recv_timeout(LONG).unwrap();
    assert_eq!(job.bytes, [2]);
    answer.send(Ok(picture(2))).unwrap();
    assert_eq!(second.await.unwrap(), Ok(picture(2)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_is_dropped_keeps_its_turn() {
    let (threads, jobs) = threads(LONG, LONG);
    let spawn_decode = |byte: u8| {
        let threads = Arc::clone(&threads);
        tokio::spawn(async move { threads.decode(vec![byte]).await })
    };
    let dropped = spawn_decode(1);
    let (_, _, answer) = jobs.recv_timeout(LONG).unwrap();
    dropped.abort();
    assert!(dropped.await.unwrap_err().is_cancelled());
    let next = spawn_decode(2);
    assert!(jobs.recv_timeout(Duration::from_millis(50)).is_err());
    answer.send(Ok(picture(1))).unwrap();
    let (job, _, answer) = jobs.recv_timeout(LONG).unwrap();
    assert_eq!(job.bytes, [2]);
    answer.send(Ok(picture(2))).unwrap();
    assert_eq!(next.await.unwrap(), Ok(picture(2)));
}

#[tokio::test]
async fn a_thread_that_takes_too_long_is_told_to_stop() {
    let (threads, jobs) = threads(LONG, Duration::from_millis(20));
    let given_up = threads.encode(vec![0; 4], BITMAP).await;
    assert_eq!(given_up, Err(PictureThreadError::Timeout));
    let (_, stop, answer) = jobs.recv_timeout(LONG).unwrap();
    assert_eq!(stop.check(), Err(PictureError::Stopped));
    // Nobody hears it, and the thread ends.
    answer.send(Ok(picture(1))).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_that_hangs_holds_up_no_later_one() {
    let (threads, jobs) = threads(Duration::from_millis(20), LONG);
    let given_up = threads.decode(vec![1]).await;
    assert_eq!(given_up, Err(PictureThreadError::Timeout));
    let (_, _, hanging) = jobs.recv_timeout(LONG).unwrap();
    // The first thread still runs. The next one has its turn, and gives up as well.
    let next = tokio::time::timeout(LONG, threads.decode(vec![2])).await;
    assert_eq!(next, Ok(Err(PictureThreadError::Timeout)));
    let (job, _, answer) = jobs.recv_timeout(LONG).unwrap();
    assert_eq!(job.bytes, [2]);
    for answer in [hanging, answer] {
        answer.send(Ok(picture(1))).unwrap();
    }
}

#[tokio::test]
async fn the_real_work_makes_a_png_of_a_bitmap() {
    let decoder = Arc::new(FakeDecoder);
    let threads = PictureThreads::new(Arc::new(PictureWorker { decoder }), LONG, LONG);
    let bitmap = vec![
        30, 20, 10, 255, 200, 100, 50, 255, 0, 0, 255, 255, 255, 0, 0, 255,
    ];
    let shape = BitmapShape {
        width: 2,
        height: 2,
        order: BitmapOrder::Bgra,
    };
    let read = read_png(&threads.encode(bitmap, shape).await.unwrap());
    let expected = [
        10, 20, 30, 255, 50, 100, 200, 255, 255, 0, 0, 255, 0, 0, 255, 255,
    ];
    assert_eq!(
        (read.width, read.height, read.rgba.as_slice()),
        (2, 2, expected.as_slice())
    );
    let wrong = threads.encode(vec![0; 12], shape).await;
    assert_eq!(wrong, Err(PictureThreadError::Failed));
    let decoded = threads
        .decode(b"\0\0\0\x18ftypheic".to_vec())
        .await
        .unwrap();
    assert_eq!((decoded.width, decoded.height), (3, 2));
}
