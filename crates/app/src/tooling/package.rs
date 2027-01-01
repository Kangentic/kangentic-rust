//! The package command: builds the installer of this system, opens it, and compares what is in it with the list in
//! `shipped.rs`. Tauri's bundler makes the one of Windows and of macOS, and `linux.rs` the two of Linux.
//!
//! It signs when it is asked to (`signing.rs`), sends nothing and installs nothing.

mod chromium;
mod libraries;
mod linux;
pub mod names;
mod oldest_system;
mod signing;
mod windows;

use std::collections::BTreeMap;
use std::env::consts::{ARCH, EXE_SUFFIX, OS};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use kangentic_crash_reports::address_for_a_build;
use kangentic_program::identity::{
    APP_ID, APPLE_TEAM, COMMAND, PRODUCT, PUBLISHER, TITLE, UPDATES, program_on,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::command::Screens;
use crate::error::AppError;
use crate::place::Place;
use crate::shipped::{self, HOOK_PROGRAM, NOTICES, SPAWN_HELPER, Shipped, Source, VIEWER_FOLDER};
use crate::tooling::left_out;
use crate::tooling::live::{self, cargo, finish, plain};

use self::chromium::Chromium;
use self::linux::Package;
use self::names::{Release, check_reports};
use self::signing::Signer;

const TAURI_VERSION: &str = "2.13.1";

/// The profile of the root `Cargo.toml` for a package. Its first start is some 300 ms shorter than `release`'s.
const PROFILE: &str = "ship";

/// Makes the hook program carry Microsoft's C runtime, as `tauri-build` does for the app's own. An agent starts
/// it from a folder of its own, on computers that may not have that runtime.
const CARRY_RUNTIME: [&str; 11] = [
    "/NODEFAULTLIB:libvcruntimed.lib",
    "/NODEFAULTLIB:vcruntime.lib",
    "/NODEFAULTLIB:vcruntimed.lib",
    "/NODEFAULTLIB:libcmtd.lib",
    "/NODEFAULTLIB:msvcrt.lib",
    "/NODEFAULTLIB:msvcrtd.lib",
    "/NODEFAULTLIB:libucrt.lib",
    "/NODEFAULTLIB:libucrtd.lib",
    "/DEFAULTLIB:libcmt.lib",
    "/DEFAULTLIB:libvcruntime.lib",
    "/DEFAULTLIB:ucrt.lib",
];

/// The file of a package that says where its updates are. Without it the app never looks for one.
const PLACE_OF_UPDATES: &str = "app-update.yml";

/// Every file of a folder, with `/` between its parts, and what is in it.
type Contents = BTreeMap<String, [u8; 32]>;

/// `without_runtime`: build it although this computer has no C++ runtime that is new enough to ship.
/// `built_screens`: take the screens and the viewer's page that `screens` made.
/// `signed`: sign every program in it, and stop at one that has no signature in the end.
pub fn run(
    place: &Place,
    without_runtime: bool,
    built_screens: bool,
    signed: bool,
) -> Result<ExitCode, AppError> {
    let signer = Signer::of(signed, APPLE_TEAM, OS)?;
    let checkout = place.checkout()?;
    let tools = Tools::find(place)?;
    let target = left_out::workspace(cargo(checkout))?.target;
    let list = shipped::list(OS, ARCH);
    let chromium = Chromium::find(checkout)?;
    let sources = Sources {
        checkout,
        target: &target,
        chromium: &chromium,
    };
    if built_screens && !checkout.join("crates/app/screens/index.html").is_file() {
        return Err(AppError::NotWhole(
            "nobody has built the screens".to_owned(),
        ));
    }
    let screens = checkout.join("crates/app/screens");
    check_reports(
        address_for_a_build().as_deref(),
        built_screens.then_some(&*screens),
    )?;
    // Whatever can be missing or wrong comes before the screens, which take minutes.
    for file in &list {
        if let Source::Npm(_) | Source::Checkout(_) | Source::Chromium(_) = file.from {
            sources
                .of(file)
                .map_err(AppError::io("cannot make the package"))?;
        }
    }
    let release = Release::begin(checkout, &target)?;
    let mut hook = hook_program(checkout);
    release.tell_compiler(&mut hook, HOOK_PROGRAM);
    finish(hook, "cargo")?;
    let made = made_folder(&target);
    empty_folder(&made)?;
    let mut build = Chromium::build(checkout);
    if cfg!(windows) {
        release.tell_compiler(&mut build, shipped::CHROMIUM_STARTED);
        finish(build, "cargo")?;
        Chromium::check_built(&target.join(PROFILE))?;
    } else {
        release.tell(&mut build);
        finish(build, "cargo")?;
    }
    if built_screens {
        take_viewer(&made.join(VIEWER_FOLDER))
            .map_err(AppError::io("cannot take the viewer's page"))?;
    } else {
        live::build_viewer(checkout, &made.join(VIEWER_FOLDER))?;
    }
    let mut notices = cargo(checkout);
    notices.args(["tools", "notices"]).arg(made.join(NOTICES));
    finish(notices, "cargo tools notices")?;
    if cfg!(target_os = "macos") {
        finish(
            spawn_helper(checkout, &made.join(SPAWN_HELPER)),
            "install-spawn-helper",
        )?;
    }

    let files = target.join("package").join("files");
    empty_folder(&files)?;
    for file in &list {
        let to = files.join(&file.to);
        let copied = to.parent().map_or(Ok(()), fs::create_dir_all);
        copied
            .and_then(|()| fs::copy(sources.of(file)?, &to).map(drop))
            .map_err(AppError::io(format!("cannot copy {}", file.to)))?;
        if let Source::Built(_) | Source::Library(_) = file.from {
            let built = sources.of(file);
            let built = built.map_err(AppError::io(format!("cannot read {}", file.to)))?;
            release.take(&built, Some(&to))?;
        }
    }
    if let Some(place) = updates_of(UPDATES, APPLE_TEAM)? {
        fs::write(files.join(PLACE_OF_UPDATES), place)
            .map_err(AppError::io("cannot say where the updates are"))?;
    } else {
        println!("The package does not say where its updates are, so the app never looks for one.");
    }
    if cfg!(windows) {
        check_libraries(&files, without_runtime)?;
    }
    if cfg!(not(target_os = "linux")) {
        // Before anybody looks at what is in them, because a signature is a part of the file.
        signer.sign(checkout, &files)?;
    }
    if cfg!(target_os = "linux") {
        Chromium::take_symbols_out(&files.join(shipped::CHROMIUM_FOLDER))?;
    }

    let expected =
        contents(&files).map_err(AppError::io("cannot read the files of the package"))?;
    let settings = target.join("package").join("tauri.json");
    let mut told = names_of_app();
    told["bundle"]["resources"] = resources(&files, &expected);
    if cfg!(windows) {
        let hooks = target.join("package").join("installer.nsh");
        fs::write(&hooks, windows::hooks())
            .map_err(AppError::io("cannot write the script of the installer"))?;
        told["bundle"]["windows"] = json!({ "nsis": { "installerHooks": hooks } });
        if let Some(command) = signer.command_of_bundler(checkout) {
            told["bundle"]["windows"]["signCommand"] = command;
        }
    }
    if cfg!(target_os = "macos") {
        let shipped = made.join(shipped::CHROMIUM_PROGRAM);
        release.take(&release.built(shipped::CHROMIUM_PROGRAM), Some(&shipped))?;
        let mut parts = chromium.parts_of_mac(&made, &shipped, APP_ID)?;
        // For this Mac alone. An app with parts of Chromium does not start unsigned. The signer puts a name in its place.
        parts["signingIdentity"] = json!("-");
        told["bundle"]["macOS"] = parts;
    }
    if let Some(command) = release.before_bundling() {
        told["build"] = json!({ "beforeBundleCommand": command });
    }
    fs::write(&settings, told.to_string())
        .map_err(AppError::io("cannot write the settings of the package"))?;

    if built_screens {
        println!("The package has the screens that were built before.");
    } else {
        live::build_screens(place, Screens::Small, false)?;
    }
    let bundles = target.join(PROFILE).join("bundle");
    empty_folder(&bundles)?;
    if cfg!(target_os = "linux") {
        let mut build = linux::build(checkout);
        release.tell(&mut build);
        finish(build, "cargo")?;
        let package = Package::of(checkout)?;
        let tree = target.join("package").join("tree");
        let icon = checkout.join("crates/app/icons/icon.png");
        let program = Package::lay_out(&tree, &files, &icon)?;
        let built = release.built(linux::PROGRAM);
        fs::copy(&built, &program).map_err(AppError::io("cannot copy the app's program"))?;
        release.take(&built, Some(&program))?;
        package.make(&tree, &bundles, ARCH)?;
    } else {
        let mut bundler = tools.bundler(checkout, &settings, signer)?;
        release.tell_bundler(&mut bundler);
        finish(bundler, "tauri")?;
        if cfg!(target_os = "macos") {
            let app = bundles.join("macos").join(format!("{PRODUCT}.app"));
            signer.pack_mac(checkout, &app, &bundles)?;
        }
    }
    let mut installers = Vec::new();
    find_installers(&bundles, &mut installers)
        .map_err(AppError::io("cannot read the bundler's folder"))?;
    if installers.is_empty() {
        return Err(AppError::NotWhole(
            "the bundler made no installer".to_owned(),
        ));
    }
    for installer in &installers {
        say_size("The installer", installer);
        let opened = target.join("package").join("opened");
        let is_signed = |opened: &Path| {
            if cfg!(target_os = "linux") {
                return Ok(());
            }
            signer.check(checkout, &[installer, opened])
        };
        check_installer(
            &tools,
            installer,
            &opened,
            &expected,
            without_runtime,
            is_signed,
        )?;
    }
    release.finish()?;
    println!(
        "The names for its reports are in {}",
        release.folder.display()
    );
    Ok(ExitCode::SUCCESS)
}

struct Tools {
    /// Tauri's bundler. Linux needs none.
    tauri: Option<PathBuf>,
    /// 7-Zip, which reads the installers of Windows.
    opener: Option<PathBuf>,
}

impl Tools {
    fn find(place: &Place) -> Result<Self, AppError> {
        let folder = &place.tools_dir;
        let tauri = (!cfg!(target_os = "linux"))
            .then(|| folder.join("bin").join(format!("cargo-tauri{EXE_SUFFIX}")));
        if let Some(path) = tauri.as_ref().filter(|path| !path.is_file()) {
            let how = format!(
                "Run: cargo install tauri-cli --version {TAURI_VERSION} --locked --root \"{}\"",
                folder.display()
            );
            return Err(AppError::NoTool {
                path: path.clone(),
                how,
            });
        }
        let opener = cfg!(windows).then(|| {
            let programs = std::env::var_os("ProgramFiles").unwrap_or_default();
            Path::new(&programs).join("7-Zip").join("7z.exe")
        });
        if let Some(path) = opener.as_ref().filter(|path| !path.is_file()) {
            let how =
                "Install 7-Zip from https://www.7-zip.org, which opens the finished installer"
                    .to_owned();
            return Err(AppError::NoTool {
                path: path.clone(),
                how,
            });
        }
        Ok(Self { tauri, opener })
    }

    fn bundler(
        &self,
        checkout: &Path,
        settings: &Path,
        signer: Signer,
    ) -> Result<Command, AppError> {
        let tauri = self
            .tauri
            .as_ref()
            .ok_or_else(|| AppError::NotWhole("this system has no bundler".to_owned()))?;
        let mut command = plain(tauri, &checkout.join("crates").join("app"));
        command.args(["build", "--ci"]);
        if cfg!(target_os = "macos") {
            command.args(["--features", "chromium-in-app"]);
        } else if !signer.signs() {
            command.arg("--no-sign");
        }
        command.arg("--bundles");
        command.arg(match (cfg!(target_os = "macos"), signer.signs()) {
            (false, _) => "nsis",
            (true, false) => "dmg",
            // The bundler takes the app away again when nobody asked for it.
            (true, true) => "app,dmg",
        });
        command.arg("--config").arg(settings);
        command.args(["--", "--profile", PROFILE]);
        command.stdin(Stdio::null());
        Ok(command)
    }

    /// Puts what an installer holds into an empty folder.
    fn open(&self, installer: &Path, opened: &Path) -> Result<(), AppError> {
        let ending = installer.extension().unwrap_or_default().to_string_lossy();
        let folder = installer.parent().unwrap_or(Path::new("."));
        if let Some(opener) = &self.opener {
            let mut open = plain(opener, folder);
            open.args(["x", "-y", "-bso0", "-bsp0"]);
            open.arg(format!("-o{}", opened.display())).arg(installer);
            open.stdin(Stdio::null());
            return finish(open, "7-Zip");
        }
        match &*ending {
            "deb" => {
                let mut open = plain(Path::new("dpkg-deb"), folder);
                open.arg("--extract").arg(installer).arg(opened);
                finish(open, "dpkg-deb")
            }
            "rpm" => {
                let failed = || AppError::io("cannot open the rpm");
                let packed = opened.with_extension("tgz");
                let mut unwrap = plain(Path::new("rpm2archive"), folder);
                unwrap.arg("-");
                unwrap.stdin(fs::File::open(installer).map_err(failed())?);
                unwrap.stdout(fs::File::create(&packed).map_err(failed())?);
                finish(unwrap, "rpm2archive")?;
                let mut open = plain(Path::new("tar"), opened);
                open.arg("-xzf").arg(&packed);
                finish(open, "tar")
            }
            _ => {
                let mut open = plain(Path::new("hdiutil"), folder);
                open.args(["attach", "-readonly", "-nobrowse", "-quiet", "-mountpoint"]);
                open.arg(opened).arg(installer);
                finish(open, "hdiutil")
            }
        }
    }

    /// An image of macOS is a disk until somebody takes it out.
    fn close(opened: &Path) -> Result<(), AppError> {
        if !cfg!(target_os = "macos") {
            return Ok(());
        }
        let mut close = plain(Path::new("hdiutil"), Path::new("/"));
        close.args(["detach", "-quiet"]).arg(opened);
        finish(close, "hdiutil")
    }
}

/// The original's own build of it, with the check that it does its work.
fn spawn_helper(checkout: &Path, to: &Path) -> Command {
    let mut command = plain(Path::new("node"), checkout);
    let build = "const build = require('./build/install-spawn-helper.js'); const [helperPath] = process.argv.slice(1); \
                 build.compileSpawnHelper({ outputPath: helperPath }); build.verifySpawnHelper({ helperPath });";
    command.args(["-e", build]).arg(to);
    command
}

fn hook_program(checkout: &Path) -> Command {
    let mut command = cargo(checkout);
    command.args([
        "rustc",
        "--profile",
        PROFILE,
        "-p",
        "kangentic-agent-core",
        "--bin",
        HOOK_PROGRAM,
    ]);
    if cfg!(all(windows, target_env = "msvc")) {
        command.arg("--");
        for argument in CARRY_RUNTIME {
            command.args(["-C", &format!("link-arg={argument}")]);
        }
    }
    command
}

/// The viewer's page as `screens` left it beside this program.
fn take_viewer(folder: &Path) -> io::Result<()> {
    let built = shipped::beside_this_program()?.join(VIEWER_FOLDER);
    fs::create_dir_all(folder)?;
    for file in fs::read_dir(built)? {
        let file = file?;
        fs::copy(file.path(), folder.join(file.file_name()))?;
    }
    Ok(())
}

fn made_folder(target: &Path) -> PathBuf {
    target.join("package").join("made")
}

struct Sources<'a> {
    checkout: &'a Path,
    target: &'a Path,
    chromium: &'a Chromium,
}

impl Sources<'_> {
    /// Where a file of the list is now, or why it is not there.
    fn of(&self, file: &Shipped) -> io::Result<PathBuf> {
        let found = match &file.from {
            Source::Built(name) => self
                .target
                .join(PROFILE)
                .join(format!("{name}{EXE_SUFFIX}")),
            Source::Library(name) => self.target.join(PROFILE).join(format!("{name}.dll")),
            Source::Checkout(path) => self.checkout.join(path),
            Source::Made(path) => made_folder(self.target).join(path),
            Source::Chromium(name) => self.chromium.file(name),
            // A worktree has none of its own, and stands inside the checkout that has.
            Source::Npm(path) => {
                let mut places = self
                    .checkout
                    .ancestors()
                    .map(|above| above.join("node_modules").join(path));
                places.find(|place| place.is_file()).unwrap_or_else(|| {
                    // Named in the error below.
                    self.checkout.join("node_modules").join(path)
                })
            }
        };
        if found.is_file() {
            Ok(found)
        } else {
            let why = format!("{} is missing", found.display());
            Err(io::Error::new(io::ErrorKind::NotFound, why))
        }
    }
}

/// The folders under `target` that only this command writes.
fn empty_folder(folder: &Path) -> Result<(), AppError> {
    let failed = || AppError::io(format!("cannot empty {}", folder.display()));
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(failed())?;
    }
    fs::create_dir_all(folder).map_err(failed())
}

/// Each folder with programs has what they ask for, or it is a part of Windows.
fn check_libraries(files: &Path, without_runtime: bool) -> Result<(), AppError> {
    let mut folders = vec![files.to_path_buf()];
    let failed = || AppError::io("cannot read the files of the package");
    for entry in fs::read_dir(files).map_err(failed())? {
        let path = entry.map_err(failed())?.path();
        if path.is_dir() {
            folders.push(path);
        }
    }
    for folder in folders {
        if !without_runtime {
            libraries::add_runtime(&folder)?;
        }
        check_missing(&folder, without_runtime)?;
    }
    Ok(())
}

fn check_missing(folder: &Path, without_runtime: bool) -> Result<(), AppError> {
    if let Some(what) = libraries::missing_in(folder)?.check(folder, without_runtime)? {
        println!("NOT FOR OTHER COMPUTERS: {what}.");
    }
    Ok(())
}

/// The files the bundler packs beside the program. It is never a file of the crate: `tauri-build` copies each
/// file it names whenever the crate is compiled.
fn resources(files: &Path, contents: &Contents) -> Value {
    let places = contents.keys().map(|place| {
        let from = files.join(place).to_string_lossy().replace('\\', "/");
        (from, Value::String(place.clone()))
    });
    Value::Object(places.collect())
}

/// What the file for the updates holds, when the app of this build has any. The folder is the one the Electron app downloads to.
fn place_of_updates(repository: &str) -> Option<String> {
    let (owner, name) = repository.split_once('/')?;
    Some(format!(
        "provider: github\nowner: {owner}\nrepo: {name}\nupdaterCacheDirName: {COMMAND}-updater\n"
    ))
}

/// Only the names of a release have a team of Apple. An app with them that looks for no update would stay on its version for ever.
fn updates_of(repository: &str, team: &str) -> Result<Option<String>, AppError> {
    let place = place_of_updates(repository);
    if place.is_none() && !team.is_empty() {
        let message = "the names of a release have no repository for its updates";
        return Err(AppError::NotWhole(message.to_owned()));
    }
    Ok(place)
}

/// The names of this build. `tauri.conf.json` has the port's, for a build that is no package.
fn names_of_app() -> Value {
    json!({
        "productName": PRODUCT,
        "identifier": APP_ID,
        "mainBinaryName": program_on(OS),
        "bundle": { "publisher": PUBLISHER, "shortDescription": TITLE },
    })
}

fn contents(folder: &Path) -> io::Result<Contents> {
    let mut found = Contents::new();
    read_into(folder, "", &mut found)?;
    Ok(found)
}

fn read_into(folder: &Path, above: &str, found: &mut Contents) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let place = format!("{above}{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            read_into(&entry.path(), &format!("{place}/"), found)?;
        } else if kind.is_symlink() {
            // An app of macOS has links to folders. What counts is where one leads.
            let leads_to = fs::read_link(entry.path())?;
            found.insert(
                place,
                Sha256::digest(leads_to.to_string_lossy().as_bytes()).into(),
            );
        } else {
            let mut about = Sha256::new_with_prefix(fs::read(entry.path())?);
            // A program that lost the right to run is another file.
            about.update([u8::from(may_run(&entry.metadata()?))]);
            found.insert(place, about.finalize().into());
        }
    }
    Ok(())
}

#[cfg(unix)]
fn may_run(about: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;

    about.permissions().mode() & 0o111 != 0
}

/// Windows goes by the name.
#[cfg(not(unix))]
const fn may_run(_: &fs::Metadata) -> bool {
    false
}

fn find_installers(folder: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let ending = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if path.is_file() && ["exe", "dmg", "deb", "rpm"].contains(&ending.as_str()) {
            found.push(path);
        } else if path.is_dir() {
            // The bundler leaves the unpacked app beside the installer on macOS.
            find_installers(&path, found)?;
        }
    }
    Ok(())
}

fn check_installer(
    tools: &Tools,
    installer: &Path,
    opened: &Path,
    expected: &Contents,
    without_runtime: bool,
    is_signed: impl Fn(&Path) -> Result<(), AppError>,
) -> Result<(), AppError> {
    empty_folder(opened)?;
    tools.open(installer, opened)?;
    let found = contents(opened).map_err(AppError::io("cannot read the opened installer"));
    let signed = is_signed(opened);
    Tools::close(opened)?;
    let faults = differences(&Layout::of(OS), expected, &found?);
    if !faults.is_empty() {
        return Err(AppError::NotWhole(faults.join(", ")));
    }
    signed?;
    if cfg!(target_os = "linux") {
        linux::check_sandbox(installer)?;
    }
    // The app's own program is made by the bundler, so nothing before this has looked at what it asks for.
    if cfg!(windows) {
        check_missing(opened, without_runtime)?;
    }
    println!(
        "It has all {} files of the list, unchanged, and the program",
        expected.len()
    );
    // The image of macOS is closed again.
    if !cfg!(target_os = "macos") {
        println!("Opened, it is at {}", opened.display());
    }
    Ok(())
}

/// Where an installer of a system has the files of the list, and what it has beside them.
struct Layout {
    /// The folder of the list's files, with a `/` behind it.
    files: String,
    /// What has to be there too, the app's own program first.
    needs: Vec<String>,
    /// What the bundler adds: whole places, and folders with a `/` behind them.
    adds: Vec<String>,
}

impl Layout {
    fn of(system: &str) -> Self {
        let program = program_on(system);
        let texts = |places: &[&str]| places.iter().map(|place| (*place).to_owned()).collect();
        match system {
            "windows" => Self {
                files: String::new(),
                needs: vec![format!("{program}.exe")],
                adds: texts(&["$PLUGINSDIR/", "uninstall.exe"]),
            },
            "macos" => {
                let inside = format!("{PRODUCT}.app/Contents");
                let parts = chromium::places_of_mac();
                let needs = [format!("MacOS/{program}")].into_iter().chain(parts);
                let adds = [
                    "Frameworks/",
                    "_CodeSignature/",
                    "Info.plist",
                    "PkgInfo",
                    "Resources/icon.icns",
                    // The signer adds it (`addOpener`), and a link to it below `Frameworks`.
                    "Resources/open-after-update/",
                ];
                // The window that shows the app and the folder it goes to.
                let mut around: Vec<String> = texts(&[
                    "Applications",
                    ".background/",
                    ".DS_Store",
                    ".VolumeIcon.icns",
                ]);
                around.extend(adds.map(|place| format!("{inside}/{place}")));
                Self {
                    files: format!("{inside}/Resources/"),
                    needs: needs.map(|place| format!("{inside}/{place}")).collect(),
                    adds: around,
                }
            }
            _ => Self {
                files: format!("usr/lib/{PRODUCT}/"),
                needs: vec![
                    linux::program_place(),
                    linux::command_place(),
                    linux::old_place(),
                    linux::kind_place(),
                    linux::manifest_place(),
                ],
                // The entry of the menu and its icon.
                adds: texts(&["usr/share/"]),
            },
        }
    }

    fn adds(&self, place: &str) -> bool {
        self.needs.iter().any(|needed| needed == place)
            || self
                .adds
                .iter()
                .any(|added| place == added || (added.ends_with('/') && place.starts_with(added)))
    }
}

fn differences(layout: &Layout, expected: &Contents, found: &Contents) -> Vec<String> {
    let mut faults = Vec::new();
    for (place, content) in expected {
        match found.get(&format!("{}{place}", layout.files)) {
            None => faults.push(format!("{place} is not in it")),
            Some(other) if other != content => faults.push(format!("{place} is another file")),
            Some(_) => {}
        }
    }
    let missing = layout
        .needs
        .iter()
        .filter(|place| !found.contains_key(*place));
    faults.extend(missing.map(|place| format!("{place} is not in it")));
    let is_listed = |place: &str| {
        let listed = place.strip_prefix(&layout.files);
        listed.is_some_and(|listed| expected.contains_key(listed))
    };
    let strangers = found
        .keys()
        .filter(|place| !is_listed(place) && !layout.adds(place));
    faults.extend(strangers.map(|place| format!("{place} is not in the list")));
    faults
}

fn say_size(what: &str, file: &Path) {
    let size = fs::metadata(file).map_or(0, |about| about.len());
    println!("{what}: {} ({size} bytes)", file.display());
}

#[cfg(test)]
mod tests {
    use kangentic_updates::KIND_FILE;
    use kangentic_updates::feed::{PLACE_FILE, Place, Updates};

    use super::*;

    fn files(names: &[(&str, u8)]) -> Contents {
        let files = names
            .iter()
            .map(|(name, content)| ((*name).to_owned(), [*content; 32]));
        files.collect()
    }

    #[test]
    fn an_installer_has_each_file_as_it_is_and_no_other() {
        let expected = files(&[("agent-hook.exe", 1), ("search/onnxruntime.dll", 2)]);
        let own = [
            ("KangenticPort.exe", 8),
            ("uninstall.exe", 9),
            ("$PLUGINSDIR/System.dll", 7),
        ];
        let mut found = expected.clone();
        found.extend(files(&own));
        let layout = Layout::of("windows");
        assert_eq!(differences(&layout, &expected, &found), [""; 0]);

        let found = files(&[("agent-hook.exe", 5), ("notes.txt", 1)]);
        assert_eq!(
            differences(&layout, &expected, &found),
            [
                "agent-hook.exe is another file",
                "search/onnxruntime.dll is not in it",
                "KangenticPort.exe is not in it",
                "notes.txt is not in the list",
            ]
        );
    }

    #[test]
    fn a_package_of_linux_has_them_in_its_own_folder() {
        let expected = files(&[("agent-hook", 1)]);
        let whole = files(&[
            ("usr/bin/kangentic-port", 7),
            ("opt/KangenticPort/kangentic-port", 7),
            ("usr/lib/KangenticPort/kangentic-port", 8),
            ("usr/lib/KangenticPort/agent-hook", 1),
            ("usr/lib/KangenticPort/package-type", 3),
            ("usr/lib/KangenticPort/resources/linux-base.json", 5),
            ("usr/share/applications/kangentic-port.desktop", 4),
        ]);
        let layout = Layout::of("linux");
        assert_eq!(differences(&layout, &expected, &whole), [""; 0]);
        // The app reads there which package updates it.
        assert_eq!(linux::kind_place(), format!("{}{KIND_FILE}", layout.files));
        let mut other = whole.clone();
        other.remove("usr/lib/KangenticPort/agent-hook").unwrap();
        other.insert("agent-hook".to_owned(), [1; 32]);
        assert_eq!(
            differences(&layout, &expected, &other),
            ["agent-hook is not in it", "agent-hook is not in the list"]
        );
    }

    /// With such a file a package of the port would fetch the app that people have.
    #[test]
    fn no_package_from_here_looks_for_updates() {
        assert_eq!(place_of_updates(UPDATES), None);
        let released = place_of_updates("owner/name").unwrap();
        let read = Updates::read(&released).unwrap();
        let (owner, repo) = ("owner".to_owned(), "name".to_owned());
        assert_eq!(read.place, Place::GitHub { owner, repo });
        assert_eq!(read.cache_folder, "kangentic-port-updater");
        assert_eq!(PLACE_OF_UPDATES, PLACE_FILE);
        // Of a release it is a fault, and not a choice.
        assert_eq!(updates_of(UPDATES, APPLE_TEAM).unwrap(), None);
        assert!(updates_of("", "TEAM123456").is_err());
        assert_eq!(
            updates_of("owner/name", "TEAM123456").unwrap(),
            Some(released)
        );
        // One that lies in an installer all the same stops the build.
        for system in ["windows", "linux", "macos"] {
            let layout = Layout::of(system);
            let needs = layout.needs.iter();
            let mut found: Contents = needs.map(|place| (place.clone(), [1; 32])).collect();
            let place = format!("{}{PLACE_OF_UPDATES}", layout.files);
            found.insert(place.clone(), [1; 32]);
            assert_eq!(
                differences(&layout, &Contents::new(), &found),
                [format!("{place} is not in the list")]
            );
        }
    }

    #[test]
    fn an_app_of_macos_without_a_helper_is_not_whole() {
        let layout = Layout::of("macos");
        let mut found: Contents = layout
            .needs
            .iter()
            .map(|place| (place.clone(), [1; 32]))
            .collect();
        let expected = files(&[("spawn-helper", 2)]);
        found.extend(files(&[(
            "KangenticPort.app/Contents/Resources/spawn-helper",
            2,
        )]));
        assert_eq!(differences(&layout, &expected, &found), [""; 0]);
        let helper = "KangenticPort.app/Contents/Frameworks/KangenticPort Helper (GPU).app/Contents/MacOS/KangenticPort Helper (GPU)";
        found.remove(helper).unwrap();
        assert_eq!(
            differences(&layout, &expected, &found),
            [format!("{helper} is not in it")]
        );
    }

    #[test]
    fn the_bundler_puts_each_file_where_the_list_says() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("search")).unwrap();
        fs::write(folder.path().join("search").join("one.dll"), "1").unwrap();
        let found = contents(folder.path()).unwrap();
        let settings = resources(folder.path(), &found);
        let places = settings.as_object().unwrap();
        let (from, to) = places.iter().next().unwrap();
        assert!(
            from.ends_with("/search/one.dll") && !from.contains('\\'),
            "{from}"
        );
        assert_eq!(to, "search/one.dll");
        assert_eq!(places.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_may_not_run_is_another_file() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("agent-hook");
        fs::write(&program, "1").unwrap();
        let with = |mode| {
            fs::set_permissions(&program, fs::Permissions::from_mode(mode)).unwrap();
            contents(folder.path()).unwrap()
        };
        assert_eq!(with(0o755), with(0o775));
        assert_ne!(with(0o755), with(0o644));
    }

    #[test]
    fn a_file_that_is_not_there_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let file = Shipped {
            from: Source::Npm("no-such-package/one.dll".to_owned()),
            to: "one.dll".to_owned(),
        };
        let sources = Sources {
            checkout: folder.path(),
            target: folder.path(),
            chromium: &Chromium::in_folder(folder.path()),
        };
        let refused = sources.of(&file).unwrap_err();
        assert!(
            refused.to_string().contains("one.dll is missing"),
            "{refused}"
        );
    }
}
