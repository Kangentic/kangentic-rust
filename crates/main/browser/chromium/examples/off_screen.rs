//! A trial of a page with no window of its own, which is what native Wayland and macOS would need. Chromium draws
//! into memory, and this program takes each picture and sends the mouse. Run by hand on Linux, in the test
//! container only, because the sandbox is off:
//!
//! ```text
//! cargo run -p kangentic-chromium-pane --features engine --example chromium_off_screen -- --ozone-platform=headless
//! ```
//!
//! What it showed, on native Wayland too: 1280 x 800 at 60 pictures a second or more, 0.2 ms to copy one, and a
//! click seen after 16 ms.

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("this trial runs on Linux");
}

#[cfg(target_os = "linux")]
#[expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a trial that stops at the first error"
)]
mod linux {
    use std::process::ExitCode;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use cef::*;

    const WIDTH: i32 = 1280;
    const HEIGHT: i32 = 800;
    /// Every frame changes the whole page, and a click turns it from blue to red.
    const PAGE: &str = "data:text/html,<title>one</title><body style='margin:0;height:100vh'><script>\
        let n=0,red=0;onmousedown=()=>red=1;(function draw(){n=(n+1)%256;\
        document.body.style.background=red?`rgb(255,0,${n})`:`rgb(0,${n},255)`;requestAnimationFrame(draw)})()</script>";
    const RUNS_FOR: Duration = Duration::from_secs(8);
    const CLICKS_AFTER: Duration = Duration::from_secs(5);

    #[derive(Default)]
    struct Seen {
        first: Option<Instant>,
        clicked: Option<Instant>,
        red_after: Option<Duration>,
        frames: u32,
        copying: Duration,
        /// The app would give this one to its window.
        picture: Vec<u8>,
        shared: u32,
    }

    wrap_app! {
        struct Trial;

        impl App {}
    }

    wrap_render_handler! {
        struct Pictures {
            seen: Arc<Mutex<Seen>>,
        }

        impl RenderHandler {
            fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
                if let Some(rect) = rect {
                    *rect = Rect { x: 0, y: 0, width: WIDTH, height: HEIGHT };
                }
            }

            fn on_accelerated_paint(
                &self,
                _browser: Option<&mut Browser>,
                _type: PaintElementType,
                _dirty_rects: Option<&[Rect]>,
                _info: Option<&AcceleratedPaintInfo>,
            ) {
                self.seen.lock().unwrap().shared += 1;
            }

            fn on_paint(
                &self,
                browser: Option<&mut Browser>,
                _type: PaintElementType,
                _dirty_rects: Option<&[Rect]>,
                buffer: *const u8,
                width: i32,
                height: i32,
            ) {
                let mut seen = self.seen.lock().unwrap();
                let length = usize::try_from(width * height * 4).unwrap();
                let started = Instant::now();
                // SAFETY: Chromium hands over this many bytes, for the time of this call.
                let bytes = unsafe { std::slice::from_raw_parts(buffer, length) };
                seen.picture.clear();
                seen.picture.extend_from_slice(bytes);
                seen.copying += started.elapsed();
                seen.frames += 1;
                let first = *seen.first.get_or_insert(started);
                // Blue, green, red.
                let is_red = seen.picture[2] == 255;
                if is_red && seen.red_after.is_none() {
                    seen.red_after = seen.clicked.map(|clicked| clicked.elapsed());
                }
                let host = browser.and_then(|browser| browser.host());
                let Some(host) = host else { return };
                if first.elapsed() > CLICKS_AFTER && seen.clicked.is_none() {
                    seen.clicked = Some(Instant::now());
                    drop(seen);
                    let at = MouseEvent { x: 100, y: 100, modifiers: 0 };
                    host.send_mouse_click_event(Some(&at), MouseButtonType::LEFT, 0, 1);
                    host.send_mouse_click_event(Some(&at), MouseButtonType::LEFT, 1, 1);
                } else if first.elapsed() > RUNS_FOR {
                    host.close_browser(1);
                }
            }
        }
    }

    wrap_life_span_handler! {
        struct Life;

        impl LifeSpanHandler {
            fn on_before_close(&self, _browser: Option<&mut Browser>) {
                quit_message_loop();
            }
        }
    }

    wrap_client! {
        struct Page {
            seen: Arc<Mutex<Seen>>,
        }

        impl Client {
            fn render_handler(&self) -> Option<RenderHandler> {
                Some(Pictures::new(self.seen.clone()))
            }
            fn life_span_handler(&self) -> Option<LifeSpanHandler> {
                Some(Life::new())
            }
        }
    }

    pub fn main() -> ExitCode {
        let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
        let arguments = args::Args::new();
        let mut app = Trial::new();
        let code = execute_process(
            Some(arguments.as_main_args()),
            Some(&mut app),
            std::ptr::null_mut(),
        );
        if code >= 0 {
            return ExitCode::from(u8::try_from(code).unwrap_or(1));
        }
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings {
            no_sandbox: 1,
            windowless_rendering_enabled: 1,
            root_cache_path: folder.path().to_str().unwrap().into(),
            log_severity: LogSeverity::DISABLE,
            ..Default::default()
        };
        let started = Instant::now();
        let is_there = initialize(
            Some(arguments.as_main_args()),
            Some(&settings),
            Some(&mut app),
            std::ptr::null_mut(),
        );
        assert_eq!(is_there, 1, "Chromium did not start");
        let seen = Arc::new(Mutex::new(Seen::default()));
        let shares = std::env::args().any(|argument| argument == "--share-textures");
        let window = WindowInfo {
            windowless_rendering_enabled: 1,
            shared_texture_enabled: i32::from(shares),
            runtime_style: RuntimeStyle::ALLOY,
            ..Default::default()
        };
        let settings = BrowserSettings {
            windowless_frame_rate: 60,
            ..Default::default()
        };
        let made = browser_host_create_browser(
            Some(&window),
            Some(&mut Page::new(Arc::clone(&seen))),
            Some(&PAGE.into()),
            Some(&settings),
            None,
            None,
        );
        assert_eq!(made, 1, "Chromium did not open a page");
        run_message_loop();
        let seen = std::mem::take(&mut *seen.lock().unwrap());
        shutdown();
        let first = seen.first.expect("a picture");
        println!("first picture after {:?}", first - started);
        println!(
            "{:.1} pictures a second of {WIDTH} x {HEIGHT}, {:?} to copy one, {} shared",
            f64::from(seen.frames) / RUNS_FOR.as_secs_f64(),
            seen.copying / seen.frames.max(1),
            seen.shared,
        );
        println!("a click is in the picture after {:?}", seen.red_after);
        ExitCode::from(u8::from(seen.red_after.is_none()))
    }
}
