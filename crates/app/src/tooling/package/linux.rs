//! The deb and the rpm, made by the tools of their own formats, `dpkg-deb` and `rpmbuild`.
//!
//! Tauri's bundler makes neither, because it puts WebKitGTK among what each package asks for, and the app has our own
//! Chromium. What a package asks for stands in `tauri.linux.conf.json`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kangentic_program::identity::{COMMAND, PRODUCT, PUBLISHER, TITLE};
use kangentic_updates::home::base;
use serde_json::Value;

use super::oldest_system::OldestSystem;
use super::{Contents, contents, empty_folder};
use crate::error::AppError;
use crate::shipped::CHROMIUM_FOLDER;
use crate::tooling::live::{cargo, finish, plain};

/// The app's program as Cargo calls it. A package calls it [`COMMAND`].
pub const PROGRAM: &str = "kangentic-app";

/// Chromium shuts its pages in with this program, which has to be root's and to run as root.
const SANDBOX: &str = "chrome-sandbox";

/// Everybody may read and start it, and it runs as its owner.
const RUNS_AS_ROOT: u32 = 0o4755;

/// Builds the program as `tauri build` does: with this feature it takes its screens out of itself.
pub fn build(checkout: &Path) -> Command {
    let mut command = cargo(checkout);
    command.args(["build", "--profile", super::PROFILE, "-p", PROGRAM]);
    command.args(["--bin", PROGRAM, "--features", "tauri/custom-protocol"]);
    // As the bundler hands them to `tauri-build`.
    command.env("TAURI_CONFIG", super::names_of_app().to_string());
    command
}

/// What a package says of itself.
pub struct Package {
    version: &'static str,
    section: String,
    for_deb: Vec<String>,
    for_rpm: Vec<String>,
}

impl Package {
    pub fn of(checkout: &Path) -> Result<Self, AppError> {
        let read = |name: &str| -> Result<Value, AppError> {
            let file = checkout.join("crates").join("app").join(name);
            let text = fs::read(&file)
                .map_err(AppError::io("cannot read the settings of the packages"))?;
            serde_json::from_slice(&text)
                .map_err(|error| AppError::NotWhole(format!("{name}: {error}")))
        };
        Self::from(&read("tauri.linux.conf.json")?)
            .ok_or_else(|| AppError::NotWhole("the settings of the packages".to_owned()))
    }

    fn from(linux: &Value) -> Option<Self> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let list =
            |value: &Value| -> Option<Vec<String>> { value.as_array()?.iter().map(text).collect() };
        let linux = &linux["bundle"]["linux"];
        Some(Self {
            version: env!("CARGO_PKG_VERSION"),
            section: text(&linux["deb"]["section"])?,
            for_deb: list(&linux["deb"]["depends"])?,
            for_rpm: list(&linux["rpm"]["depends"])?,
        })
    }

    /// Makes both in `bundles`, out of `tree`, which has every file where it is installed.
    pub fn make(&self, tree: &Path, bundles: &Path, processor: &str) -> Result<(), AppError> {
        let failed = || AppError::io("cannot write what the package can start");
        let files = contents(tree).map_err(failed())?;
        let oldest = OldestSystem::of(tree, &files)?;
        println!("The packages need glibc {} or later.", oldest.glibc);
        let manifest = tree.join(manifest_place());
        manifest
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&manifest, base::manifest(self.version, &oldest.glibc)))
            .map_err(failed())?;
        say_kind(tree, "rpm")?;
        self.make_rpm(tree, &bundles.join("rpm"), processor, &oldest)?;
        say_kind(tree, "deb")?;
        self.make_deb(tree, &bundles.join("deb"), processor, &oldest)
    }

    fn make_deb(
        &self,
        tree: &Path,
        folder: &Path,
        processor: &str,
        oldest: &OldestSystem,
    ) -> Result<(), AppError> {
        let failed = || AppError::io("cannot write what the deb says of itself");
        fs::create_dir_all(folder).map_err(failed())?;
        let processor = match processor {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            other => other,
        };
        let files = contents(tree).map_err(failed())?;
        let size = size_of(tree, &files).map_err(failed())?;
        let about = tree.join("DEBIAN");
        empty_folder(&about)?;
        let control = self.control(processor, size, &oldest.for_deb()?);
        fs::write(about.join("control"), control).map_err(failed())?;
        fs::write(about.join("postinst"), after_install_of_deb()).map_err(failed())?;
        // `dpkg --verify` finds a file with it that somebody changed. A link is no file to it.
        let mut sums = plain(Path::new("md5sum"), tree);
        let is_file = |place: &&String| !tree.join(place).is_symlink();
        sums.arg("--").args(files.keys().filter(is_file));
        sums.stdout(fs::File::create(about.join("md5sums")).map_err(failed())?);
        finish(sums, "md5sum")?;
        // `dpkg-deb` refuses a folder that others may not read.
        set_modes(&about).map_err(failed())?;
        let_run(&about.join("postinst")).map_err(failed())?;
        let name = format!("{PRODUCT}_{}_{processor}.deb", self.version);
        let mut pack = plain(Path::new("dpkg-deb"), tree);
        // Every dpkg reads xz, and so does `tar` on a system without dpkg, where 0.77.0 unpacks a deb itself. What Ubuntu takes
        // when nobody says, the dpkg of Debian 11 does not read.
        pack.args(["--root-owner-group", "-Zxz", "--build", "."])
            .arg(folder.join(name));
        finish(pack, "dpkg-deb")
    }

    fn control(&self, processor: &str, size: u64, oldest: &str) -> String {
        format!(
            "Package: {COMMAND}\nVersion: {}\nArchitecture: {processor}\nInstalled-Size: {}\nMaintainer: {PUBLISHER}\nSection: {}\n\
             Priority: optional\nPre-Depends: {oldest}\nDepends: {}\nDescription: {TITLE}\n",
            self.version,
            size.div_ceil(1024),
            self.section,
            self.for_deb.join(", "),
        )
    }

    fn make_rpm(
        &self,
        tree: &Path,
        folder: &Path,
        processor: &str,
        oldest: &OldestSystem,
    ) -> Result<(), AppError> {
        empty_folder(folder)?;
        let work = folder.join("work");
        fs::create_dir_all(&work).map_err(AppError::io("cannot make a folder for the rpm"))?;
        let recipe = work.join("app.spec");
        fs::write(&recipe, self.recipe(tree, processor, oldest))
            .map_err(AppError::io("cannot write what the rpm says of itself"))?;
        let mut pack = plain(Path::new("rpmbuild"), &work);
        pack.args(["-bb", "--quiet", "--target", processor]);
        for (name, place) in [("_topdir", &*work), ("_rpmdir", folder)] {
            pack.arg("--define")
                .arg(format!("{name} {}", place.display()));
        }
        pack.arg(&recipe);
        finish(pack, "rpmbuild")?;
        fs::remove_dir_all(&work).map_err(AppError::io("cannot take the folder of the rpm away"))
    }

    /// `rpmbuild` would take the names out of the programs, look for what they need and add links to them. All of that is off:
    /// the files go in as they are, and the package asks for what the settings name and for the oldest system it runs on.
    fn recipe(&self, tree: &Path, processor: &str, oldest: &OldestSystem) -> String {
        let asks: String = self
            .for_rpm
            .iter()
            .chain(&oldest.for_rpm())
            .map(|library| format!("Requires: {library}\n"))
            .collect();
        format!(
            "%global debug_package %{{nil}}\n%global __os_install_post %{{nil}}\n%global _build_id_links none\n\
             %global _binary_payload w6.gzdio\n%global _rpmfilename {PRODUCT}-{version}-1.{processor}.rpm\n\
             Name: {COMMAND}\nVersion: {version}\nRelease: 1\nSummary: {TITLE}\nLicense: {}\nAutoReqProv: no\n{asks}\n\
             %description\n{TITLE}\n\n\
             %install\nmkdir -p \"%{{buildroot}}\"\ncp -a \"{tree}/.\" \"%{{buildroot}}/\"\n\n\
             %posttrans\n{}\n\
             %files\n%defattr(-,root,root,-)\n/{}\n/{}\n/usr/lib/{PRODUCT}\n/{}\n/{}\n",
            env!("CARGO_PKG_LICENSE"),
            take_command_back(),
            command_place(),
            old_place(),
            menu_place(),
            icon_place(),
            version = self.version,
            tree = tree.display(),
        )
    }

    /// Puts all but the app's program where it is installed, below `tree`. `files` are those of the list in `shipped.rs`.
    pub fn lay_out(tree: &Path, files: &Path, icon: &Path) -> Result<PathBuf, AppError> {
        let failed = || AppError::io("cannot lay out the package");
        empty_folder(tree)?;
        let of_app = tree.join("usr").join("lib").join(PRODUCT);
        for place in contents(files).map_err(failed())?.keys() {
            copy(&files.join(place), &of_app.join(place)).map_err(failed())?;
        }
        copy(icon, &tree.join(icon_place())).map_err(failed())?;
        let menu = tree.join(menu_place());
        menu.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&menu, menu_entry()))
            .map_err(failed())?;
        let program = tree.join(program_place());
        link(&command_leads_to(), &tree.join(command_place())).map_err(failed())?;
        let old = format!("../../{}", program_place());
        link(&old, &tree.join(old_place())).map_err(failed())?;
        Ok(program)
    }
}

/// An update has to be of the kind that is installed, and the app reads here which one that is.
fn say_kind(tree: &Path, kind: &str) -> Result<(), AppError> {
    fs::write(tree.join(kind_place()), kind)
        .and_then(|()| set_modes(tree))
        .map_err(AppError::io("cannot say which kind of package it is"))
}

/// The entry of the menu. The window has the name of the program for its class, so the desktop shows it with this icon.
fn menu_entry() -> String {
    format!(
        "[Desktop Entry]\nCategories=Development;\nComment={TITLE}\nExec={COMMAND}\nStartupWMClass={COMMAND}\nIcon={COMMAND}\n\
         Name={PRODUCT}\nTerminal=false\nType=Application\n"
    )
}

/// The app's program lies with its files, as the Electron app's does.
pub fn program_place() -> String {
    format!("usr/lib/{PRODUCT}/{COMMAND}")
}

/// The file that names the kind of the package.
pub fn kind_place() -> String {
    format!("usr/lib/{PRODUCT}/package-type")
}

/// The file that says what the package can start from the home folder, and which system it needs.
pub fn manifest_place() -> String {
    format!("usr/lib/{PRODUCT}/{}", base::MANIFEST.join("/"))
}

/// What a person types, a link to the program.
pub fn command_place() -> String {
    format!("usr/bin/{COMMAND}")
}

fn command_leads_to() -> String {
    format!("../lib/{PRODUCT}/{COMMAND}")
}

/// Where the Electron app has its program. After an update that one starts itself again from there, so a link stands in its place.
pub fn old_place() -> String {
    format!("opt/{PRODUCT}/{COMMAND}")
}

/// The Electron app makes its command one of `update-alternatives`, and takes the file away when it goes, which is after the
/// files of this package are there. So this puts the link back, and leaves no alternative that leads to the old program.
fn take_command_back() -> String {
    format!(
        "if command -v update-alternatives > /dev/null 2>&1; then\n  \
         update-alternatives --remove {COMMAND} /{} > /dev/null 2>&1 || true\nfi\n\
         ln -sfn {} /{}\n",
        old_place(),
        command_leads_to(),
        command_place(),
    )
}

/// `dpkg` calls it for other reasons too, such as an update that was broken off.
fn after_install_of_deb() -> String {
    format!(
        "#!/bin/sh\nset -e\nif [ \"$1\" = configure ]; then\n{}fi\n",
        take_command_back()
    )
}

/// Without the right owner and mode Chromium starts no page on a system that lets no program shut itself in.
pub fn check_sandbox(package: &Path) -> Result<(), AppError> {
    let folder = package.parent().unwrap_or(Path::new("."));
    let mut list = if package.extension().is_some_and(|ending| ending == "deb") {
        let mut list = plain(Path::new("dpkg-deb"), folder);
        list.arg("--contents");
        list
    } else {
        let mut list = plain(Path::new("rpm"), folder);
        list.args(["--query", "--package", "--list", "--verbose"]);
        list
    };
    let listed = list.arg(package).stdin(Stdio::null()).output();
    let listed = listed.map_err(AppError::io("cannot list what the package holds"))?;
    if is_sandbox_whole(&String::from_utf8_lossy(&listed.stdout)) {
        return Ok(());
    }
    Err(AppError::NotWhole(format!(
        "{SANDBOX} does not run as root in {}",
        package.display()
    )))
}

/// Reads a list as `ls -l` writes it. `dpkg-deb` has the owner and the group in one word, and `rpm` in two behind a number.
fn is_sandbox_whole(list: &str) -> bool {
    let place = format!("/{CHROMIUM_FOLDER}/{SANDBOX}");
    let line = list.lines().find(|line| line.trim_end().ends_with(&place));
    line.is_some_and(|line| {
        let words: Vec<_> = line.split_whitespace().collect();
        let is_of_root = matches!(&*words, [_, "root/root", ..] | [_, _, "root", "root", ..]);
        words.first() == Some(&"-rwsr-xr-x") && is_of_root
    })
}

fn menu_place() -> String {
    format!("usr/share/applications/{COMMAND}.desktop")
}

/// `icons/icon.png` has this size.
fn icon_place() -> String {
    format!("usr/share/icons/hicolor/512x512/apps/{COMMAND}.png")
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::copy(from, to).map(drop)
}

fn link(leads_to: &str, link: &Path) -> io::Result<()> {
    if let Some(folder) = link.parent() {
        fs::create_dir_all(folder)?;
    }
    #[cfg(unix)]
    return std::os::unix::fs::symlink(leads_to, link);
    // Only a test on another system gets here. What it compares are the places.
    #[cfg(not(unix))]
    fs::write(link, leads_to)
}

fn size_of(tree: &Path, files: &Contents) -> io::Result<u64> {
    let sizes = files
        .keys()
        .map(|place| Ok(tree.join(place).symlink_metadata()?.len()));
    sizes.sum()
}

/// The mode of a file does not depend on who builds the package: what may run may be run by all, and the rest read by all.
#[cfg(unix)]
fn set_modes(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let set = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode));
    set(folder, 0o755)?;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_symlink() {
            continue;
        }
        if path.is_dir() {
            set_modes(&path)?;
        } else if path.ends_with(Path::new(CHROMIUM_FOLDER).join(SANDBOX)) {
            set(&path, RUNS_AS_ROOT)?;
        } else {
            let may_run = path.metadata()?.permissions().mode() & 0o111 != 0;
            set(&path, if may_run { 0o755 } else { 0o644 })?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn let_run(script: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    fs::set_permissions(script, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn let_run(_: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Only Linux makes these packages.
#[cfg(not(unix))]
fn set_modes(_: &Path) -> io::Result<()> {
    let _ = (CHROMIUM_FOLDER, SANDBOX, RUNS_AS_ROOT);
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package() -> Package {
        Package::of(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
    }

    fn oldest() -> OldestSystem {
        OldestSystem {
            glibc: "2.35".to_owned(),
            glibcxx: None,
            libraries: [("libc.so.6".to_owned(), "GLIBC_2.35".to_owned())].into(),
        }
    }

    #[test]
    fn a_package_asks_for_gtk_and_for_no_other_browser() {
        let package = package();
        let deb = package.control("amd64", 2049, &oldest().for_deb().unwrap());
        assert!(
            deb.starts_with("Package: kangentic-port\nVersion: "),
            "{deb}"
        );
        assert!(
            deb.contains("\nArchitecture: amd64\nInstalled-Size: 3\n"),
            "{deb}"
        );
        assert!(deb.contains("libgtk-3-0t64 | libgtk-3-0, "), "{deb}");
        assert!(deb.ends_with('\n'), "dpkg-deb refuses it otherwise");
        // Before it touches the version that is there.
        assert!(deb.contains("\nPre-Depends: libc6 (>= 2.35)\n"), "{deb}");
        let rpm = package.recipe(Path::new("/tree"), "x86_64", &oldest());
        assert!(
            rpm.contains("\nRequires: libc.so.6(GLIBC_2.35)(64bit)\n"),
            "{rpm}"
        );
        assert!(
            rpm.contains("\nRequires: libgtk-3.so.0()(64bit)\n"),
            "{rpm}"
        );
        assert!(rpm.contains("\nName: kangentic-port\n"), "{rpm}");
        for text in [deb, rpm] {
            assert!(!text.to_lowercase().contains("webkit"), "{text}");
            assert!(!text.to_lowercase().contains("gstreamer"), "{text}");
        }
    }

    #[test]
    fn every_file_lies_where_the_app_looks_for_it() {
        let folder = tempfile::tempdir().unwrap();
        let files = folder.path().join("files");
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/icon.png"),
            &files.join("search").join("one.so"),
        )
        .unwrap();
        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/icon.png");
        // Where a PNG says how wide it is.
        assert_eq!(fs::read(&icon).unwrap()[16..20], 512_u32.to_be_bytes());
        let tree = folder.path().join("tree");
        let program = Package::lay_out(&tree, &files, &icon).unwrap();
        assert_eq!(program, tree.join("usr/lib/KangenticPort/kangentic-port"));
        let places: Vec<_> = contents(&tree).unwrap().into_keys().collect();
        assert_eq!(
            places,
            [
                "opt/KangenticPort/kangentic-port",
                "usr/bin/kangentic-port",
                "usr/lib/KangenticPort/search/one.so",
                "usr/share/applications/kangentic-port.desktop",
                "usr/share/icons/hicolor/512x512/apps/kangentic-port.png",
            ]
        );
        // 0.77.0 unpacks this package into the home folder when it finds `resources/linux-base.json` beside that link, and would
        // never let go of its own package. Without the file it asks the package manager to install this one.
        let of_old_app = places.iter().filter(|place| place.starts_with("opt/"));
        assert_eq!(of_old_app.collect::<Vec<_>>(), [&old_place()]);
        // The desktop starts what the entry names, and knows the window and its icon by the name of that program.
        let menu = tree.join("usr/share/applications/kangentic-port.desktop");
        let menu = fs::read_to_string(menu).unwrap();
        let name = program.file_name().unwrap().to_str().unwrap();
        for key in ["Exec", "StartupWMClass", "Icon"] {
            assert!(menu.contains(&format!("\n{key}={name}\n")), "{menu}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_command_and_the_place_of_the_old_app_lead_to_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/icon.png");
        let files = folder.path().join("files");
        fs::create_dir(&files).unwrap();
        let tree = folder.path().join("tree");
        let program = Package::lay_out(&tree, &files, &icon).unwrap();
        copy(&icon, &program).unwrap();
        for place in [command_place(), old_place()] {
            let found = tree.join(&place).canonicalize().unwrap();
            assert_eq!(found, program.canonicalize().unwrap(), "{place}");
        }
        // The program is counted once.
        let size = size_of(&tree, &contents(&tree).unwrap()).unwrap();
        let whole = 2 * fs::metadata(&icon).unwrap().len();
        assert!(size > whole && size < whole + 1024, "{size}");
    }

    #[test]
    fn both_packages_put_the_command_back_after_the_old_app_took_it_away() {
        let deb = after_install_of_deb();
        assert!(deb.starts_with("#!/bin/sh\nset -e\nif [ \"$1\" = configure ]; then\n"));
        // The old removal script of an rpm runs after `%post`, and before `%posttrans`.
        let rpm = package().recipe(Path::new("/tree"), "x86_64", &oldest());
        let (_, after) = rpm.split_once("\n%posttrans\n").unwrap();
        for script in [&*deb, after] {
            assert!(
                script.contains(
                    "\nln -sfn ../lib/KangenticPort/kangentic-port /usr/bin/kangentic-port\n"
                ),
                "{script}"
            );
            assert!(script.contains("--remove kangentic-port /opt/KangenticPort/kangentic-port "));
        }
    }

    #[test]
    fn a_package_whose_sandbox_does_not_run_as_root_is_not_whole() {
        let place = "/usr/lib/KangenticPort/chromium/chrome-sandbox";
        let deb = |mode: &str, owner: &str| {
            format!(
                "drwxr-xr-x root/root 0 2027-01-01 00:00 ./usr/\n{mode} {owner} 15 2027-01-01 00:00 .{place}\n"
            )
        };
        let rpm =
            |mode: &str, owner: &str| format!("{mode}    1 {owner}  15 Jan  1 00:00 {place}\n");
        assert!(is_sandbox_whole(&deb("-rwsr-xr-x", "root/root")));
        assert!(is_sandbox_whole(&rpm("-rwsr-xr-x", "root     root")));
        assert!(!is_sandbox_whole(&deb("-rwxr-xr-x", "root/root")));
        assert!(!is_sandbox_whole(&deb("-rwsr-xr-x", "dev/dev")));
        assert!(!is_sandbox_whole(&rpm("-rwsr-xr-x", "dev      dev")));
        assert!(!is_sandbox_whole(""));
    }

    #[cfg(unix)]
    #[test]
    fn each_package_says_which_kind_it_is() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(kind_place());
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        for kind in ["rpm", "deb"] {
            say_kind(folder.path(), kind).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), kind);
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o7777, 0o644);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_sandbox_alone_runs_as_root_whatever_the_builder_allows() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = tempfile::tempdir().unwrap();
        let mode = |place: &str| {
            let about = fs::metadata(folder.path().join(place)).unwrap();
            about.permissions().mode() & 0o7777
        };
        let places = [
            ("chromium/chrome-sandbox", 0o644, 0o4755),
            ("chromium/kangentic-chromium", 0o700, 0o755),
            ("chromium/icudtl.dat", 0o600, 0o644),
            ("other/chrome-sandbox", 0o775, 0o755),
        ];
        for (place, before, _) in places {
            let path = folder.path().join(place);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, place).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(before)).unwrap();
        }
        set_modes(folder.path()).unwrap();
        for (place, _, after) in places {
            assert_eq!(mode(place), after, "{place}");
        }
        assert_eq!(mode("chromium"), 0o755);
    }
}
