//! The deb and the rpm, made by the tools of their own formats, `dpkg-deb` and `rpmbuild`.
//!
//! Tauri's bundler makes neither, because it puts WebKitGTK among what each package asks for, and the app has our own
//! Chromium. What a package asks for stands in `tauri.linux.conf.json`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use super::{Contents, contents, empty_folder};
use crate::error::AppError;
use crate::live::{cargo, finish, plain};
use crate::shipped::{CHROMIUM_FOLDER, PRODUCT};

/// The app's program.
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
    command
}

/// What a package says of itself.
pub struct Package {
    /// As both package managers call it.
    name: String,
    version: &'static str,
    publisher: String,
    description: String,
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
        Self::from(&read("tauri.conf.json")?, &read("tauri.linux.conf.json")?)
            .ok_or_else(|| AppError::NotWhole("the settings of the packages".to_owned()))
    }

    fn from(all: &Value, linux: &Value) -> Option<Self> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let list =
            |value: &Value| -> Option<Vec<String>> { value.as_array()?.iter().map(text).collect() };
        let linux = &linux["bundle"]["linux"];
        Some(Self {
            name: name_of(PRODUCT),
            version: env!("CARGO_PKG_VERSION"),
            publisher: text(&all["bundle"]["publisher"])?,
            description: text(&all["bundle"]["shortDescription"])?,
            section: text(&linux["deb"]["section"])?,
            for_deb: list(&linux["deb"]["depends"])?,
            for_rpm: list(&linux["rpm"]["depends"])?,
        })
    }

    /// Makes both in `bundles`, out of `tree`, which has every file where it is installed.
    pub fn make(&self, tree: &Path, bundles: &Path, processor: &str) -> Result<(), AppError> {
        set_modes(tree).map_err(AppError::io("cannot set the modes of the package"))?;
        self.make_rpm(tree, &bundles.join("rpm"), processor)?;
        self.make_deb(tree, &bundles.join("deb"), processor)
    }

    fn make_deb(&self, tree: &Path, folder: &Path, processor: &str) -> Result<(), AppError> {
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
        fs::write(about.join("control"), self.control(processor, size)).map_err(failed())?;
        // `dpkg --verify` finds a file with it that somebody changed.
        let mut sums = plain(Path::new("md5sum"), tree);
        sums.arg("--").args(files.keys());
        sums.stdout(fs::File::create(about.join("md5sums")).map_err(failed())?);
        finish(sums, "md5sum")?;
        // `dpkg-deb` refuses a folder that others may not read.
        set_modes(&about).map_err(failed())?;
        let name = format!("{PRODUCT}_{}_{processor}.deb", self.version);
        let mut pack = plain(Path::new("dpkg-deb"), tree);
        // Every dpkg reads gzip. What Ubuntu takes by itself, the one of Debian 11 does not.
        pack.args(["--root-owner-group", "-Zgzip", "-z6", "--build", "."])
            .arg(folder.join(name));
        finish(pack, "dpkg-deb")
    }

    fn control(&self, processor: &str, size: u64) -> String {
        format!(
            "Package: {}\nVersion: {}\nArchitecture: {processor}\nInstalled-Size: {}\nMaintainer: {}\nSection: {}\n\
             Priority: optional\nDepends: {}\nDescription: {}\n",
            self.name,
            self.version,
            size.div_ceil(1024),
            self.publisher,
            self.section,
            self.for_deb.join(", "),
            self.description,
        )
    }

    fn make_rpm(&self, tree: &Path, folder: &Path, processor: &str) -> Result<(), AppError> {
        empty_folder(folder)?;
        let work = folder.join("work");
        fs::create_dir_all(&work).map_err(AppError::io("cannot make a folder for the rpm"))?;
        let recipe = work.join("app.spec");
        fs::write(&recipe, self.recipe(tree, processor))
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
    /// the files go in as they are, and the package asks for what the settings name.
    fn recipe(&self, tree: &Path, processor: &str) -> String {
        let asks: String = self
            .for_rpm
            .iter()
            .map(|library| format!("Requires: {library}\n"))
            .collect();
        format!(
            "%global debug_package %{{nil}}\n%global __os_install_post %{{nil}}\n%global _build_id_links none\n\
             %global _binary_payload w6.gzdio\n%global _rpmfilename {PRODUCT}-{version}-1.{processor}.rpm\n\
             Name: {}\nVersion: {version}\nRelease: 1\nSummary: {}\nLicense: {}\nAutoReqProv: no\n{asks}\n\
             %description\n{}\n\n\
             %install\nmkdir -p \"%{{buildroot}}\"\ncp -a \"{tree}/.\" \"%{{buildroot}}/\"\n\n\
             %files\n%defattr(-,root,root,-)\n/usr/bin/{PROGRAM}\n/usr/lib/{PRODUCT}\n{}\n{}\n",
            self.name,
            self.description,
            env!("CARGO_PKG_LICENSE"),
            self.description,
            format_args!("/{}", menu_place()),
            format_args!("/{}", icon_place()),
            version = self.version,
            tree = tree.display(),
        )
    }

    /// The entry of the menu. The window says `kangentic-app` for its class, so the desktop shows it with this icon.
    fn menu_entry(&self) -> String {
        format!(
            "[Desktop Entry]\nCategories=Development;\nComment={}\nExec={PROGRAM}\nStartupWMClass={PROGRAM}\nIcon={PROGRAM}\n\
             Name={PRODUCT}\nTerminal=false\nType=Application\n",
            self.description
        )
    }

    /// Puts all but the app's program where it is installed, below `tree`. `files` are those of the list in `shipped.rs`.
    pub fn lay_out(&self, tree: &Path, files: &Path, icon: &Path) -> Result<PathBuf, AppError> {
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
            .and_then(|()| fs::write(&menu, self.menu_entry()))
            .map_err(failed())?;
        let programs = tree.join("usr").join("bin");
        fs::create_dir_all(&programs).map_err(failed())?;
        Ok(programs.join(PROGRAM))
    }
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

/// `KangenticPort` is `kangentic-port` to a package manager.
fn name_of(product: &str) -> String {
    let mut name = String::new();
    for letter in product.chars() {
        if letter.is_uppercase() && !name.is_empty() {
            name.push('-');
        }
        name.extend(letter.to_lowercase());
    }
    name
}

fn menu_place() -> String {
    format!("usr/share/applications/{PRODUCT}.desktop")
}

/// `icons/icon.png` has this size.
fn icon_place() -> String {
    format!("usr/share/icons/hicolor/512x512/apps/{PROGRAM}.png")
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::copy(from, to).map(drop)
}

fn size_of(tree: &Path, files: &Contents) -> io::Result<u64> {
    let sizes = files
        .keys()
        .map(|place| Ok(tree.join(place).metadata()?.len()));
    sizes.sum()
}

/// The mode of a file does not depend on who builds the package: what may run may be run by all, and the rest read by all.
#[cfg(unix)]
fn set_modes(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let set = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode));
    set(folder, 0o755)?;
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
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

    #[test]
    fn a_package_asks_for_gtk_and_for_no_other_browser() {
        let package = package();
        let deb = package.control("amd64", 2049);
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
        let rpm = package.recipe(Path::new("/tree"), "x86_64");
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
        let program = package().lay_out(&tree, &files, &icon).unwrap();
        assert_eq!(program, tree.join("usr/bin/kangentic-app"));
        let places: Vec<_> = contents(&tree).unwrap().into_keys().collect();
        assert_eq!(
            places,
            [
                "usr/lib/KangenticPort/search/one.so",
                "usr/share/applications/KangenticPort.desktop",
                "usr/share/icons/hicolor/512x512/apps/kangentic-app.png",
            ]
        );
        // The desktop starts what the entry names, and knows the window and its icon by the name of that program.
        let menu = tree.join("usr/share/applications/KangenticPort.desktop");
        let menu = fs::read_to_string(menu).unwrap();
        let name = program.file_name().unwrap().to_str().unwrap();
        for key in ["Exec", "StartupWMClass", "Icon"] {
            assert!(menu.contains(&format!("\n{key}={name}\n")), "{menu}");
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
