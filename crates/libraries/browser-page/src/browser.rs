use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use _rustwright::{
    RUSTWRIGHT_SENDS_TELEMETRY, RustwrightBrowser, RustwrightBrowserContext,
    rustwright_connect_as_it_is, rustwright_launch_chromium,
};
use serde_json::{Value, json};

use crate::page::COMMAND;
use crate::{Page, Result};

/// What a Chromium for tests is started with, so that it is quiet, asks nobody anything and looks the same everywhere. They are
/// those of Playwright, because a page is laid out and drawn a little differently without them.
const SWITCHES: &[&str] = &[
    "--disable-field-trial-config",
    "--disable-background-networking",
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-back-forward-cache",
    "--disable-breakpad",
    "--disable-component-extensions-with-background-pages",
    "--disable-component-update",
    "--no-default-browser-check",
    "--disable-default-apps",
    "--disable-dev-shm-usage",
    "--disable-extensions",
    "--disable-features=AvoidUnnecessaryBeforeUnloadCheckSync,DestroyProfileOnBrowserClose,HttpsUpgrades,\
     HttpsFirstBalancedModeAutoEnable,LensOverlay,MediaRouter,PaintHolding,SuppressFullscreenFromUnfocusedView,\
     ThirdPartyStoragePartitioning,AvoidCorsURLLoaderRestartOnRedirect,TcpPortRandomizationWin,OptimizationHints,\
     NetworkTimeServiceQuerying,AimEnabled,PreconnectToSearch",
    "--enable-features=CDPScreenshotNewSurface,SkipListAccountsWithoutGaiaCookies",
    "--allow-pre-commit-input",
    "--disable-hang-monitor",
    "--disable-ipc-flooding-protection",
    "--disable-popup-blocking",
    "--disable-prompt-on-repost",
    "--disable-renderer-backgrounding",
    "--force-color-profile=srgb",
    "--metrics-recording-only",
    "--optimization-guide-performance-class=8",
    "--no-first-run",
    "--password-store=basic",
    "--use-mock-keychain",
    "--no-service-autorun",
    "--disable-search-engine-choice-screen",
    "--unsafely-disable-devtools-self-xss-warnings",
    "--enable-unsafe-swiftshader",
    "--disable-stack-profiler",
    "--disable-infobars",
    "--disable-sync",
    "--do-not-de-elevate",
    "--headless",
    "--hide-scrollbars",
    "--mute-audio",
    "--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4",
    "--no-sandbox",
    "--no-startup-window",
];

/// A Chromium without a window has no font settings of its own. These are the ones it has with a window.
pub(crate) fn fonts() -> Value {
    static FONTS: OnceLock<Value> = OnceLock::new();
    let all =
        FONTS.get_or_init(|| serde_json::from_str(include_str!("fonts.json")).unwrap_or_default());
    all[std::env::consts::OS].clone()
}

/// Whether the engine in this program can report its use to its makers. It cannot: that part is not compiled.
pub const fn sends_telemetry() -> bool {
    RUSTWRIGHT_SENDS_TELEMETRY
}

/// How a browser is started. Without a program it looks for an installed one.
#[derive(Clone, Debug, Default)]
pub struct Launch {
    pub program: Option<PathBuf>,
    /// Added to those that every browser here has.
    pub switches: Vec<String>,
    /// Left out of those that every browser here has, such as `--hide-scrollbars`.
    pub without: Vec<String>,
}

/// A Chromium. One that `launch` started has no window, and ends with `close` or with the last copy.
#[derive(Clone)]
pub struct Browser {
    engine: std::sync::Arc<RustwrightBrowser>,
}

/// How the pages of a context are.
#[derive(Clone, Debug)]
pub struct ContextOptions {
    pub viewport: (u32, u32),
    pub device_scale_factor: f64,
    /// Such as `en-US`, or nothing for that of the computer.
    pub locale: Option<String>,
    /// Such as `Pacific/Auckland`, or nothing for that of the computer.
    pub timezone: Option<String>,
    /// What a page may do without asking, such as `clipboard-read`, by the names that Playwright has for them.
    pub permissions: Vec<String>,
}

impl Default for ContextOptions {
    fn default() -> Self {
        Self {
            viewport: (1280, 720),
            device_scale_factor: 1.0,
            locale: None,
            timezone: None,
            permissions: Vec::new(),
        }
    }
}

/// Pages that share cookies and storage with each other, and with no page of another context.
#[derive(Clone)]
pub struct Context {
    engine: RustwrightBrowserContext,
    options: ContextOptions,
}

/// The name that the protocol has for a permission.
fn permission(name: &str) -> &str {
    match name {
        "clipboard-read" => "clipboardReadWrite",
        "clipboard-write" => "clipboardSanitizedWrite",
        "microphone" => "audioCapture",
        "camera" => "videoCapture",
        name => name,
    }
}

impl Browser {
    pub fn launch(how: &Launch) -> Result<Self> {
        let switches: Vec<&str> = SWITCHES
            .iter()
            .copied()
            .filter(|switch| !how.without.iter().any(|one| one == switch))
            .chain(how.switches.iter().map(String::as_str))
            .collect();
        let mut options = json!({
            "headless": true,
            "args": switches,
            "ignore_all_default_args": true,
            // It would hide from a page that a program drives the browser. A test has nothing to hide, and pays for it.
            "stealth": false,
        });
        if let Some(program) = &how.program {
            options["executable_path"] = json!(program);
        }
        let engine = rustwright_launch_chromium(&options.to_string())?;
        Ok(Self {
            engine: std::sync::Arc::new(engine),
        })
    }

    /// Takes a browser that runs already, such as the one inside another program. `close` leaves it running.
    pub fn connect(address: &str, limit: Duration) -> Result<Self> {
        Ok(Self {
            engine: std::sync::Arc::new(rustwright_connect_as_it_is(address, limit)?),
        })
    }

    /// The pages that are open, for a browser that opens them itself. They keep their size, their medium and what says that a program drives
    /// them. The engine sets in them what it needs to drive them: each counts as focused, and a choice of files goes to the engine. Each
    /// call gives new handles, and `Page::id` says which page one is.
    pub fn pages(&self, limit: Duration) -> Result<Vec<Page>> {
        let open = self.engine.pages(limit)?;
        Ok(open.into_iter().map(Page::found).collect())
    }

    /// Whether this page is still open, whoever closed it.
    pub fn has(&self, page: &Page) -> Result<bool> {
        let id = json!(page.id());
        let known = self
            .engine
            .send_command("Target.getTargets", json!({}), COMMAND)?;
        let known = known["targetInfos"].as_array();
        Ok(known.is_some_and(|all| all.iter().any(|one| one["targetId"] == id)))
    }

    pub fn is_connected(&self) -> bool {
        self.engine.is_connected()
    }

    /// Asks the browser for its version, which one that hangs does not answer in this time.
    pub fn answers(&self, limit: Duration) -> bool {
        let asked = self
            .engine
            .send_command("Browser.getVersion", json!({}), limit);
        asked.is_ok()
    }

    pub fn new_context(&self, options: ContextOptions) -> Result<Context> {
        let engine = self.engine.new_context(None)?;
        if !options.permissions.is_empty() {
            let permissions: Vec<&str> = options
                .permissions
                .iter()
                .map(|name| permission(name))
                .collect();
            let grant = json!({
                "browserContextId": engine.context_id(),
                "permissions": permissions,
            });
            self.engine
                .send_command("Browser.grantPermissions", grant, COMMAND)?;
        }
        Ok(Context { engine, options })
    }

    pub fn close(&self) -> Result<()> {
        Ok(self.engine.close()?)
    }
}

impl Context {
    pub fn new_page(&self) -> Result<Page> {
        Page::new(self.engine.new_page()?, &self.options)
    }

    /// Closes its pages, and forgets what they stored.
    pub fn close(&self) -> Result<()> {
        Ok(self.engine.close(None)?)
    }
}
