//! The live command: the window over a server that sends it every edit.
//!
//! It starts three programs and ends none of them. Ctrl+C in the terminal reaches them all. Closing the
//! window leaves the server running until then, because a mistake in code that ends processes could
//! end somebody's own agents or servers. `preview` starts the same programs, and ends them itself
//! (`preview/children.rs`).

pub mod browser;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use kangentic_run_guard::RunGuard;
use sha2::{Digest, Sha256};

use crate::command::{Named, Screens};
use crate::dev::IS_DEV;
use crate::error::AppError;
use crate::place::{Place, original_program};
use crate::shipped::{self, HOOK_PROGRAM, VIEWER_FOLDER};
use crate::tooling::compiler;
use crate::tooling::left_out;
use crate::tooling::package::names;
use crate::tooling::page_linker;
use crate::tooling::page_step;
use crate::window::{self, Shows};

/// The version in the root `Cargo.toml`. `dx` and the library refuse to work together otherwise.
const DX_VERSION: &str = "0.7.10";
/// The version in the root `Cargo.toml` too. `dx` keeps the program of that version among its own tools.
const BINDGEN_VERSION: &str = "0.2.120";
/// The one `dx` 0.7.10 asks for.
const ESBUILD_VERSION: &str = "0.27.3";
/// The version of `tailwindcss` in `package-lock.json`.
const TAILWIND_VERSION: &str = "4.3.5";

pub const APP: &str = "kangentic-app";

/// The programs of the app that a checkout builds, each after its crate: the app, and what it starts from beside itself.
/// Without that one no hook of an agent arrives, and no screen says so.
const PROGRAMS: [(&str, &str); 2] = [(APP, APP), ("kangentic-agent-core", HOOK_PROGRAM)];

/// Builds all of them. In one call, because Cargo then takes the same libraries for each.
pub fn programs_build(checkout: &Path) -> Command {
    let mut build = build_of_programs(checkout, |_| true);
    // Microsoft's linker takes more words from this. Without them it writes 920 MB for a debugger with each new core. The price
    // is a backtrace without names. In Cargo's own settings the words would build every crate again.
    if cfg!(windows) {
        build.env("_LINK_", "/DEBUG:NONE");
    }
    build
}

/// Builds what stands beside the app, for a program that `cargo run` has just built. The app itself stays as it is.
pub fn beside_build(checkout: &Path) -> Command {
    build_of_programs(checkout, |program| program != APP)
}

fn build_of_programs(checkout: &Path, is_built: impl Fn(&str) -> bool) -> Command {
    let mut build = cargo(checkout);
    build.arg("build");
    for (package, program) in PROGRAMS {
        // Also the crate of one that is not built: it decides which parts the libraries have.
        build.args(["-p", package]);
        if is_built(program) {
            build.args(["--bin", program]);
        }
    }
    build.args(features(IS_DEV)).stdin(Stdio::null());
    build
}

/// What Cargo writes beside `app` for the app.
pub fn beside(app: &Path) -> impl Iterator<Item = PathBuf> {
    let names = PROGRAMS.into_iter().map(|(_, program)| program);
    let others = names.filter(|program| *program != APP);
    others.map(|program| app.with_file_name(format!("{program}{}", std::env::consts::EXE_SUFFIX)))
}

/// Says which of them are missing, for whoever looks for the reason why no agent reports. `None` when all are there.
pub fn missing_beside(app: &Path) -> Option<String> {
    let missing: Vec<String> = beside(app)
        .filter(|program| !program.is_file())
        .map(|program| program.display().to_string())
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "Missing: {}. The app hears nothing from its agents without it, so none shows as busy or waiting.",
            missing.join(", ")
        )
    })
}

/// In the data folder. Both `live` and `preview` keep there what the builds of a page take.
pub const FOLDER: &str = "live";

/// Is among the screens that were built with the tools for developers. `build.rs` looks for it.
const DEVTOOLS_MARK: &str = "devtools.txt";

/// The file among the screens with the number of their page. `build.rs` reads it for the reports of this program.
pub const PAGE_NUMBER: &str = "page-number.txt";

/// Where a small page is kept with its names, below Cargo's folder.
pub const PAGE_NAMES: &str = "page-names";

/// The functions of the page that a start and the first openings after it run, below the folder of this crate. The browser
/// compiles them ahead.
/// `scripts/port-first-functions.mjs` records it.
const FIRST_FUNCTIONS: &str = "first-functions.txt";

/// Takes the names out of what people install (`crates/port-tools/symbols`).
pub const SYMBOLS_TOOL: &str = "kangentic-symbols";

const PAGE_TARGET: &str = "wasm32-unknown-unknown";
/// The profile `dx` builds in while it serves.
const PAGE_PROFILE: &str = "wasm-dev";

/// The parts of this program that work on the page while it is built.
const OWN_STEPS: [&str; 10] = [
    include_str!("compiler.rs"),
    include_str!("compiler/side_by_side.rs"),
    include_str!("compiler/unseen.rs"),
    include_str!("left_out.rs"),
    include_str!("live.rs"),
    include_str!("page_linker.rs"),
    include_str!("page_step.rs"),
    include_str!("page_step/two_pages.rs"),
    include_str!("page_step/unchanged.rs"),
    include_str!("preview/kept_page.rs"),
];

/// Everything that decides over the page beside its sources: the same text for the same page.
pub fn tools_of_page(checkout: &Path) -> Result<String, AppError> {
    let own = OWN_STEPS
        .iter()
        .fold(Sha256::new(), |hash, step| hash.chain_update(step));
    Ok(format!(
        "dx {DX_VERSION}, wasm-bindgen {BINDGEN_VERSION}, esbuild {ESBUILD_VERSION}, tailwindcss {TAILWIND_VERSION}\n{:?}\n{:?}\n{}",
        serve_arguments(0, None, IS_DEV),
        own.finalize(),
        about_compiler(checkout)?,
    ))
}

/// The same for the program.
pub fn tools_of_program(checkout: &Path) -> Result<String, AppError> {
    Ok(format!(
        "{:?}\n{}",
        features(IS_DEV),
        about_compiler(checkout)?
    ))
}

/// The compiler, and what a person told it or Cargo.
fn about_compiler(checkout: &Path) -> Result<String, AppError> {
    let compiler = real_compiler(checkout)?;
    let about = fs::metadata(&compiler).map_err(AppError::io("cannot find the compiler"))?;
    let changed = about
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    let of_person = std::env::vars().filter(|(name, _)| decides_over_code(name));
    let own = std::env::var_os("CARGO_HOME").filter(|own| !own.is_empty());
    let own = own.map(PathBuf::from);
    let settings = own.or_else(|| std::env::home_dir().map(|home| home.join(".cargo")));
    let settings = settings
        .map(|folder| folder.join("config.toml"))
        .and_then(|file| fs::read_to_string(file).ok())
        .unwrap_or_default();
    Ok(format!(
        "{} {} {:?}\n{:?}\n{settings}",
        compiler.display(),
        about.len(),
        changed,
        of_person.collect::<BTreeMap<_, _>>(),
    ))
}

/// Cargo and the compiler take flags and settings from these.
fn decides_over_code(name: &str) -> bool {
    name.contains("RUSTFLAGS")
        || name.starts_with("CARGO_PROFILE_")
        || name.starts_with("CARGO_TARGET_WASM32")
}

/// What makes the page of a program with the tools for developers.
pub const fn features(with_devtools: bool) -> &'static [&'static str] {
    if with_devtools {
        &["--features", "devtools"]
    } else {
        &[]
    }
}

/// What `kangentic-app empty` shows. The text gives the browser something to paint.
const EMPTY_PAGE: &str = "<!doctype html><title>Kangentic Port</title><p>Empty</p>\n";

pub fn run(
    place: &Place,
    guard: &RunGuard,
    pages: &str,
    unfocused: bool,
) -> Result<ExitCode, AppError> {
    let checkout = place.checkout()?;
    let tools = Tools::find(place)?;
    let app = original_program().map_err(AppError::io("cannot tell where this program is"))?;
    if let Some(build) = browser::build(checkout, &app) {
        println!(
            "The browser that draws the window is built, which takes some minutes the first time."
        );
        finish(build, "the browser")?;
    }
    let port = free_port()?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let folder = guard.data_dir().join(FOLDER);
    let log = folder.join("page.log");
    let server = page_server(&tools, checkout, &folder, &log, port, Some(pages))?;
    // Before the server starts, so the first page has its styles.
    finish(tools.tailwind(checkout, Styles::Once), "tailwindcss")?;

    // From here on a failure leaves a program running, so everything else that can fail came before.
    let said = File::create(&log).and_then(|_| File::open(&log));
    let mut server = start(server.command, "dx")?;
    // Without it only the word that a page waits is missing.
    if let Ok(said) = said {
        print_what_comes(said);
    }
    let mut styles = start(tools.tailwind(checkout, Styles::Always), "tailwindcss");
    let shown = match &styles {
        Ok(_) => {
            let shows = Shows::Pages(address);
            show(guard, address, &shows, unfocused, &mut server)
        }
        Err(_) => Ok(ExitCode::FAILURE),
    };
    say_what_runs("dx", &mut server);
    if let Ok(styles) = &mut styles {
        say_what_runs("tailwindcss", styles);
    }
    styles?;
    shown
}

/// Prints each line as it is written, for as long as this program runs.
fn print_what_comes(file: File) {
    thread::spawn(move || {
        let (mut lines, mut line) = (BufReader::new(file), String::new());
        while let Ok(length) = lines.read_line(&mut line) {
            if length == 0 {
                thread::sleep(Duration::from_secs(1));
            }
            print!("{line}");
            line.clear();
        }
    });
}

/// `dx`, and where it puts what it makes.
pub struct PageServer {
    pub command: Command,
    /// The finished page.
    pub public: PathBuf,
    /// Where Cargo lists every file that it read for the page.
    pub sources: PathBuf,
}

/// `dx`, ready to serve the page with live updates. `folder` keeps what that takes from one start to the next, and
/// `log` hears when the page has to wait.
pub fn page_server(
    tools: &Tools,
    checkout: &Path,
    folder: &Path,
    log: &Path,
    port: u16,
    pages: Option<&str>,
) -> Result<PageServer, AppError> {
    let mut server = tools.dx(checkout);
    server.args(serve_arguments(port, pages, IS_DEV));
    stand_in(&mut server, folder, checkout)?;
    server
        .env(page_step::LOG, log)
        .env(page_step::OWNER, std::process::id().to_string());
    let workspace = left_out::workspace(cargo(checkout))?;
    if pages.is_none() {
        let names = left_out::find(cargo(checkout), &workspace, APP, features(IS_DEV))?;
        left_out::forget(&workspace.target, &names)
            .map_err(AppError::io("cannot take away what an earlier start left"))?;
        server.env(left_out::NAMES, names);
    }
    let built = workspace
        .target
        .join("dx")
        .join(APP)
        .join("debug")
        .join("web");
    let compiled = workspace.target.join(PAGE_TARGET).join(PAGE_PROFILE);
    Ok(PageServer {
        command: server,
        public: built.join("public"),
        sources: compiled.join(format!("{APP}.d")),
    })
}

/// Opens the window once the server answers, and stays until the server ends.
fn show(
    guard: &RunGuard,
    address: SocketAddr,
    shows: &Shows,
    unfocused: bool,
    server: &mut Child,
) -> Result<ExitCode, AppError> {
    println!("Live updates come from http://{address}/. Press Ctrl+C here to stop them.");
    if !wait_for(address, server) {
        return Err(AppError::ToolFailed { program: "dx" });
    }
    let closed = window::open(guard, shows, (unfocused, false), false, Named::default())?;
    println!("The window is closed. Press Ctrl+C to stop the server too.");
    let ended = server.wait().map_err(AppError::io("cannot wait for dx"))?;
    Ok(if ended.success() {
        closed
    } else {
        ExitCode::FAILURE
    })
}

/// This program ends before the one it started, so nothing in its terminal stops that one any more.
fn say_what_runs(program: &str, child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        eprintln!("{program} still runs, as process {}.", child.id());
    }
}

/// The profiles of the root `Cargo.toml`. A build of the screens is quick unless it has to be small. `Dioxus.toml`
/// leaves out the optimizer that `dx` runs after the linker.
const QUICK: &str = "wasm-check";
const SMALL: &str = "wasm-release";
const NAMED: &str = "wasm-names";

const QUICK_LEVEL: &str = r#"level = "0""#;
const SMALL_LEVEL: &str = r#"level = "z""#;

/// The settings of `dx` for a quick build and for a small one. `before` can be either: a small build that was
/// stopped half way leaves its own behind. None when it names no level.
fn both_levels(before: &str) -> Option<(String, String)> {
    let quick = before.replace(SMALL_LEVEL, QUICK_LEVEL);
    let small = quick.replace(QUICK_LEVEL, SMALL_LEVEL);
    (quick != small).then_some((quick, small))
}

/// How far `dx` optimizes, for as long as this is there. `dx` reads that from its own file only, and the file in
/// the checkout is always the quick one.
struct Level {
    settings: PathBuf,
    quick: String,
    small: bool,
}

impl Level {
    fn ask(checkout: &Path, small: bool) -> Result<Self, AppError> {
        let settings = checkout.join("crates").join("app").join("Dioxus.toml");
        let before =
            fs::read_to_string(&settings).map_err(AppError::io("cannot read Dioxus.toml"))?;
        let (quick, smallest) = both_levels(&before).ok_or_else(|| {
            AppError::io("cannot use Dioxus.toml")(std::io::Error::other(
                "it has no level of wasm_opt",
            ))
        })?;
        let wanted = if small { &smallest } else { &quick };
        if *wanted != before {
            fs::write(&settings, wanted).map_err(AppError::io("cannot write Dioxus.toml"))?;
        }
        Ok(Self {
            settings,
            quick,
            small,
        })
    }
}

impl Drop for Level {
    fn drop(&mut self) {
        if self.small
            && let Err(error) = fs::write(&self.settings, &self.quick)
        {
            eprintln!("cannot put Dioxus.toml back: {error}");
        }
    }
}

/// Builds what `screens` is for: the screens, and the viewer's page beside this program, where a package has it too.
pub fn build_pages(place: &Place, how: Screens) -> Result<ExitCode, AppError> {
    let beside =
        shipped::beside_this_program().map_err(AppError::io("cannot find this program"))?;
    build_viewer(place.checkout()?, &beside.join(VIEWER_FOLDER))?;
    build_screens(place, how, IS_DEV)
}

/// Builds the page of the artifact viewer into a folder.
pub fn build_viewer(checkout: &Path, folder: &Path) -> Result<(), AppError> {
    let mut viewer = viewer_build(checkout, folder);
    // Not for what builds the page.
    names::tell_page(
        &mut viewer,
        "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS",
        checkout,
    );
    finish(viewer, "build-page")
}

/// What builds it.
pub fn viewer_build(checkout: &Path, folder: &Path) -> Command {
    let mut viewer = cargo(checkout);
    viewer.args([
        "run",
        "-p",
        "kangentic-artifact-page",
        "--example",
        "build-page",
        "--",
    ]);
    viewer.arg(folder);
    viewer
}

/// Builds the screens and puts them where the next build of this program takes them from. That one has to have the tools
/// for developers when they have.
pub fn build_screens(
    place: &Place,
    how: Screens,
    with_devtools: bool,
) -> Result<ExitCode, AppError> {
    let small = how == Screens::Small;
    let has_names = how != Screens::Quick;
    let checkout = place.checkout()?;
    let tools = Tools::find(place)?;
    finish(tools.tailwind(checkout, Styles::Once), "tailwindcss")?;
    let target = left_out::workspace(cargo(checkout))?.target;
    let built = target.join("dx").join(APP).join("release");
    let built = built.join("web").join("public");
    // `dx` leaves the files of earlier builds there, and the program would hold every one of them.
    if built.exists() {
        fs::remove_dir_all(&built)
            .map_err(AppError::io("cannot take away the last build of dx"))?;
    }
    let mut build = tools.dx(checkout);
    let level = Level::ask(checkout, small)?;
    build.args([
        "build",
        "--web",
        "--package",
        APP,
        "--release",
        "--profile",
        match how {
            Screens::Small => SMALL,
            Screens::WithNames => NAMED,
            Screens::Quick => QUICK,
        },
        "--debug-symbols",
        // Without this `wasm-opt` takes the names out again.
        if has_names { "true" } else { "false" },
    ]);
    build.args(features(with_devtools));
    if has_names {
        build.arg("--keep-names");
    }
    if small {
        // The only variable for flags that `dx` passes on.
        names::tell_page(&mut build, "RUSTFLAGS", checkout);
    }
    finish(build, "dx")?;
    drop(level);
    if small {
        // From this very build, because a second one can come out different.
        let mut divide = cargo(checkout);
        divide.args(["run", "-p", SYMBOLS_TOOL, "--", "page"]);
        divide.arg(&built).arg(target.join(PAGE_NAMES));
        divide.arg(checkout.join("crates").join("app").join(FIRST_FUNCTIONS));
        finish(divide, SYMBOLS_TOOL)?;
    }

    // Before the old screens go, so a build that is somewhere else loses nothing.
    fs::metadata(&built).map_err(AppError::io("cannot find the screens dx built"))?;
    let screens = checkout.join("crates").join("app").join("screens");
    if screens.exists() {
        fs::remove_dir_all(&screens).map_err(AppError::io("cannot take away the old screens"))?;
    }
    copy_folder(&built, &screens).map_err(AppError::io("cannot copy the screens"))?;
    fs::write(screens.join("empty.html"), EMPTY_PAGE)
        .map_err(AppError::io("cannot write the empty page"))?;
    if with_devtools {
        fs::write(screens.join(DEVTOOLS_MARK), "")
            .map_err(AppError::io("cannot mark the screens"))?;
    }
    println!("The screens are built. The next build of {APP} has them inside.");
    Ok(ExitCode::SUCCESS)
}

/// How long Tailwind works on the styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Styles {
    Once,
    /// After each edit, until something ends it.
    Always,
}

pub struct Tools {
    dx: PathBuf,
    tailwind: PathBuf,
}

impl Tools {
    pub fn find(place: &Place) -> Result<Self, AppError> {
        let folder = &place.tools_dir;
        let end = std::env::consts::EXE_SUFFIX;
        let dx = folder.join("bin").join(format!("dx{end}"));
        let tailwind_folder = folder.join(format!("tailwindcss-{TAILWIND_VERSION}"));
        let tailwind = tailwind_folder.join(format!("tailwindcss{end}"));
        let missing = |path: &PathBuf, how: String| AppError::NoTool {
            path: path.clone(),
            how,
        };
        if !dx.is_file() {
            let how = format!(
                "Run: cargo install dioxus-cli --version {DX_VERSION} --locked --features disable-telemetry --root \"{}\"",
                folder.display()
            );
            return Err(missing(&dx, how));
        }
        if !tailwind.is_file() {
            let how = format!(
                "Save the program of your system there, from https://github.com/tailwindlabs/tailwindcss/releases/tag/v{TAILWIND_VERSION}"
            );
            return Err(missing(&tailwind, how));
        }
        Ok(Self { dx, tailwind })
    }

    pub fn tailwind(&self, checkout: &Path, styles: Styles) -> Command {
        let mut command = plain(&self.tailwind, checkout);
        let folder = Path::new("crates")
            .join("renderer")
            .join("kit")
            .join("styles");
        command.arg("-i").arg(folder.join("app.css"));
        command.arg("-o").arg(folder.join("built.css"));
        command.stdin(Stdio::null());
        if styles == Styles::Always {
            // Without `always` it stops when its input closes, and it has none.
            command.arg("--watch=always");
        }
        command
    }

    fn dx(&self, checkout: &Path) -> Command {
        let mut command = plain(&self.dx, checkout);
        command.env("DX_TELEMETRY_ENABLED", "false");
        command.stdin(Stdio::null());
        command
    }
}

/// A program as if a person started it. Cargo's own words for this program would confuse the next cargo.
pub fn plain(program: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(folder);
    #[cfg(windows)]
    if std::env::var_os(NO_CONSOLE).is_some() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    for (name, _) in std::env::vars_os().filter(|(name, _)| is_cargos_own(&name.to_string_lossy()))
    {
        command.env_remove(name);
    }
    command
}

/// Set by `scripts/port-preview.mjs`, which starts this program without a console. Windows would open a window for each program
/// that this one starts then.
#[cfg(windows)]
const NO_CONSOLE: &str = "KANGENTIC_NO_CONSOLE";

pub fn cargo(checkout: &Path) -> Command {
    plain(Path::new("cargo"), checkout)
}

/// What `cargo run` tells the program it starts. What a person sets, such as `CARGO_HOME`, stays.
fn is_cargos_own(name: &str) -> bool {
    let own = [
        "CARGO_PKG_",
        "CARGO_MANIFEST_",
        "CARGO_BIN_",
        "CARGO_CRATE_",
    ];
    own.iter().any(|start| name.starts_with(start))
        || ["CARGO", "CARGO_MAKEFLAGS", "CARGO_PRIMARY_PACKAGE"].contains(&name)
}

fn serve_arguments(port: u16, pages: Option<&str>, with_devtools: bool) -> Vec<String> {
    let port = port.to_string();
    let mut arguments = vec!["serve", "--web", "--package", pages.unwrap_or(APP)];
    if pages.is_some() {
        arguments.extend(["--example", "pages"]);
    }
    arguments.extend(["--port", &port, "--open", "false", "--interactive", "false"]);
    // Example pages are built again for a logic edit, and load again. `dx` 0.7.10 patches each crate that
    // depends on the edited one, and gives up on one that is no part of the pages, as this app is.
    if pages.is_none() {
        arguments.push("--hot-patch");
        arguments.extend(features(with_devtools));
    }
    arguments.into_iter().map(str::to_owned).collect()
}

/// Puts this program in front of the compiler, the linker and `wasm-bindgen`, under their names.
fn stand_in(server: &mut Command, folder: &Path, checkout: &Path) -> Result<(), AppError> {
    let folder = folder.join("bin");
    fs::create_dir_all(&folder).map_err(AppError::io("cannot make the live folder"))?;
    let this =
        std::env::current_exe().map_err(AppError::io("cannot tell where this program is"))?;
    let copy = folder.join(compiler::NAME);
    if !is_same_file(&this, &copy) {
        fs::copy(&this, &copy).map_err(AppError::io(
            "cannot copy this program to the live folder. If another live window of this checkout is open, stop it first",
        ))?;
    }
    let linker = folder.join(page_linker::NAME);
    for name in [&folder.join(page_step::NAME), &linker] {
        name_again(&copy, name).map_err(AppError::io("cannot name this program a second time"))?;
    }
    let compiler = real_compiler(checkout)?;
    if let Some(real) = real_linker(&compiler) {
        server.env(page_linker::REAL, real);
        server.env("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER", linker);
    }
    let mut folders = vec![folder];
    // Only then does `dx` take its tools from the path. The first page on a computer goes without, and `dx` fetches them.
    if let Some((bindgen, esbuild)) = tools_of_dx() {
        server
            .env("NO_DOWNLOADS", "1")
            .env(page_step::REAL, bindgen);
        folders.push(esbuild);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    folders.extend(std::env::split_paths(&path));
    let path: OsString = std::env::join_paths(folders).map_err(|error| {
        AppError::io("cannot put the live folder in the path")(std::io::Error::other(error))
    })?;
    server.env("PATH", path);
    server.env(compiler::REAL, compiler);
    // `dx` writes its whole environment into a file for each crate, and no crate needs these.
    let names = std::env::vars_os().map(|(name, _)| name);
    for secret in names.filter(|name| is_secret(&name.to_string_lossy())) {
        server.env_remove(secret);
    }
    // `dx` adds it to every patch. Without it here too, a crate's first edit compiles it from nothing.
    server.env(
        "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS",
        "-Crelocation-model=pic",
    );
    Ok(())
}

/// `wasm-bindgen`, and the folder of `esbuild`, where `dx` puts them. None until it fetched both.
fn tools_of_dx() -> Option<(PathBuf, PathBuf)> {
    let own = std::env::var_os("DX_HOME").map(PathBuf::from);
    let home = std::env::home_dir()?;
    let home = if cfg!(any(windows, target_os = "macos")) {
        home
    } else {
        let named = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        named.unwrap_or_else(|| home.join(".local").join("share"))
    };
    let tools = own.unwrap_or_else(|| home.join(".dx")).join("tools");
    let bindgen = tools
        .join(format!("wasm-bindgen-{BINDGEN_VERSION}"))
        .join(page_step::NAME);
    let esbuild = tools.join(format!("esbuild-{ESBUILD_VERSION}"));
    let has_both = bindgen.is_file()
        && esbuild
            .join(format!("esbuild{}", std::env::consts::EXE_SUFFIX))
            .is_file();
    has_both.then_some((bindgen, esbuild))
}

/// By its name, as people name them.
fn is_secret(name: &str) -> bool {
    let name = name.to_uppercase();
    ["TOKEN", "KEY", "SECRET", "PASSWORD", "CREDENTIAL"]
        .iter()
        .any(|word| name.contains(word))
}

/// The compiler itself, and not rustup's program that picks one. A checkout can name the one it wants.
fn real_compiler(checkout: &Path) -> Result<PathBuf, AppError> {
    let failed = || AppError::io("cannot ask the compiler where it is");
    let answer = plain(Path::new("rustc"), checkout)
        .args(["--print", "sysroot"])
        .output()
        .map_err(failed())?;
    let folder = String::from_utf8_lossy(&answer.stdout).trim().to_owned();
    let compiler = Path::new(&folder).join("bin").join(compiler::NAME);
    if answer.status.success() && compiler.is_file() {
        Ok(compiler)
    } else {
        Err(AppError::ToolFailed { program: "rustc" })
    }
}

/// The linker for wasm that comes with this compiler, where `dx` looks for it too. Without it `dx` says what is missing.
fn real_linker(compiler: &Path) -> Option<PathBuf> {
    let libraries = compiler.parent()?.with_file_name("lib").join("rustlib");
    let systems = fs::read_dir(libraries)
        .ok()?
        .flatten()
        .map(|entry| entry.path());
    let mut linkers =
        systems.map(|system| system.join("bin").join("gcc-ld").join(page_linker::NAME));
    linkers.find(|linker| linker.is_file())
}

/// Has a program write what it says to a file. A preview has no terminal.
pub fn say_to(command: &mut Command, log: &File) -> std::io::Result<()> {
    command.stdout(log.try_clone()?).stderr(log.try_clone()?);
    Ok(())
}

/// Another live window of this checkout may be using the copy, so it is replaced only when it differs.
fn is_same_file(one: &Path, other: &Path) -> bool {
    let size = |file: &Path| fs::metadata(file).map(|about| about.len()).ok();
    size(one) == size(other) && fs::read(one).ok() == fs::read(other).ok()
}

/// Gives a file a second name, which takes no room. A name that somebody uses now stays, and is the same program.
fn name_again(file: &Path, name: &Path) -> std::io::Result<()> {
    match fs::remove_file(name) {
        Err(_) if name.exists() => Ok(()),
        _ => fs::hard_link(file, name).or_else(|_| fs::copy(file, name).map(drop)),
    }
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn start(mut command: Command, program: &'static str) -> Result<Child, AppError> {
    command
        .spawn()
        .map_err(AppError::io(format!("{program} did not start")))
}

pub fn finish(command: Command, program: &'static str) -> Result<(), AppError> {
    let ended = start(command, program)?
        .wait()
        .map_err(AppError::io(format!("cannot wait for {program}")))?;
    if ended.success() {
        Ok(())
    } else {
        Err(AppError::ToolFailed { program })
    }
}

/// A port nobody uses. Another program could take it before the server does, and then `dx` says so.
fn free_port() -> Result<u16, AppError> {
    let failed = || AppError::io("cannot find a free port");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(failed())?;
    Ok(listener.local_addr().map_err(failed())?.port())
}

/// True once the server answers, and false when it ended first. A first build takes minutes, so it waits as
/// long as the server runs.
fn wait_for(address: SocketAddr, server: &mut Child) -> bool {
    loop {
        let answers = TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok();
        // Asked after it: another program can have taken the port, and then `dx` ends.
        if !matches!(server.try_wait(), Ok(None)) {
            return false;
        }
        if answers {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_the_app_or_the_example_pages_of_one_crate() {
        let app = serve_arguments(4000, None, false).join(" ");
        assert_eq!(
            app,
            "serve --web --package kangentic-app --port 4000 --open false --interactive false --hot-patch"
        );
        let with_tools = serve_arguments(4000, None, true).join(" ");
        assert_eq!(with_tools, format!("{app} --features devtools"));
        // The pages of another crate have no such feature.
        let pages = serve_arguments(4000, Some("kangentic-ui-kit"), true).join(" ");
        assert!(!pages.contains("--features"), "{pages}");
        assert!(
            pages.contains("--package kangentic-ui-kit --example pages"),
            "{pages}"
        );
        assert!(!pages.contains("--hot-patch"), "{pages}");
    }

    // runs-here: it only reads the words of the commands, and starts none.
    #[test]
    fn a_checkout_builds_every_program_that_the_app_ships() {
        for system in ["windows", "macos", "linux"] {
            for file in shipped::list(system, "x86_64") {
                // It needs Chromium. `live/browser.rs` builds the one of Windows, which is a library. For a checkout on Linux
                // somebody builds it by hand once, and has no window before (docs/contributing/developer-guide.md).
                if let shipped::Source::Built(name) = file.from
                    && name != shipped::CHROMIUM_PROGRAM
                {
                    assert!(
                        PROGRAMS.iter().any(|(_, program)| *program == name),
                        "{name}"
                    );
                }
            }
        }
        let words = |command: Command| {
            let words: Vec<_> = command
                .get_args()
                .map(|word| word.to_string_lossy().into_owned())
                .collect();
            words.join(" ")
        };
        let (all, others) = (
            words(programs_build(Path::new("."))),
            words(beside_build(Path::new("."))),
        );
        for (package, program) in PROGRAMS {
            assert!(
                all.contains(&format!("-p {package} --bin {program}")),
                "{all}"
            );
            assert!(others.contains(&format!("-p {package}")), "{others}");
            assert_eq!(
                others.contains(&format!("--bin {program}")),
                program != APP,
                "{others}"
            );
        }
    }

    #[test]
    fn says_which_program_is_missing_beside_the_app() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join(APP);
        let said = missing_beside(&app).unwrap();
        assert!(said.contains(HOOK_PROGRAM), "{said}");
        for program in beside(&app) {
            fs::write(program, "").unwrap();
        }
        assert_eq!(missing_beside(&app), None);
    }

    /// `dx` refuses a page of another version, and this program would keep it from fetching the right one.
    #[test]
    fn the_versions_are_those_of_the_workspace() {
        let workspace = include_str!("../../../../Cargo.toml");
        assert!(workspace.contains(&format!("\nwasm-bindgen = \"={BINDGEN_VERSION}\"")));
        assert!(workspace.contains(&format!("\ndioxus = {{ version = \"={DX_VERSION}\"")));
    }

    #[test]
    fn a_small_build_that_was_stopped_does_not_make_the_next_quick_one_small() {
        let quick = "[web.wasm_opt]\nlevel = \"0\"\n";
        let small = "[web.wasm_opt]\nlevel = \"z\"\n";
        let both = Some((quick.to_owned(), small.to_owned()));
        assert_eq!(both_levels(quick), both);
        assert_eq!(both_levels(small), both);
        assert_eq!(both_levels("[web.wasm_opt]\n"), None);
    }

    #[test]
    fn forgets_what_cargo_said_and_keeps_what_a_person_set() {
        for name in [
            "CARGO",
            "CARGO_PKG_NAME",
            "CARGO_MANIFEST_DIR",
            "CARGO_MAKEFLAGS",
        ] {
            assert!(is_cargos_own(name), "{name}");
        }
        for name in ["CARGO_HOME", "CARGO_TARGET_DIR", "CARGO_BUILD_JOBS", "PATH"] {
            assert!(!is_cargos_own(name), "{name}");
        }
    }

    #[test]
    fn two_free_ports_are_not_a_used_one() {
        let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        assert_ne!(free_port().unwrap(), taken.local_addr().unwrap().port());
    }

    #[test]
    fn a_variable_with_a_secret_is_known_by_its_name() {
        for name in [
            "SOME_API_KEY",
            "My_Token",
            "DB_PASSWORD",
            "CLIENT_SECRET",
            "AWS_CREDENTIALS",
        ] {
            assert!(is_secret(name), "{name}");
        }
        for name in ["PATH", "CARGO_HOME", "KANGENTIC_LIVE_RUSTC", "RUSTFLAGS"] {
            assert!(!is_secret(name), "{name}");
        }
    }

    #[test]
    fn a_second_name_is_the_new_program_after_a_change() {
        let folder = tempfile::tempdir().unwrap();
        let (one, other) = (folder.path().join("one"), folder.path().join("other"));
        for text in ["first", "second"] {
            fs::write(&one, text).unwrap();
            name_again(&one, &other).unwrap();
            assert_eq!(fs::read_to_string(&other).unwrap(), text);
        }
    }

    #[test]
    fn copies_a_folder_with_what_is_in_it() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("from"), folder.path().join("to"));
        fs::create_dir_all(from.join("assets")).unwrap();
        fs::write(from.join("assets").join("app.css"), "a").unwrap();
        copy_folder(&from, &to).unwrap();
        assert!(is_same_file(
            &from.join("assets").join("app.css"),
            &to.join("assets").join("app.css")
        ));
    }
}
