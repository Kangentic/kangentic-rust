//! The screens inside the program, unpacked while the browser starts.
//!
//! Tauri holds them packed, and unpacks one when the page asks for it. The page's program is the largest file by
//! far, and the browser needs longer to start than this needs to unpack it. So it is ready when it is asked for.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};
use tauri::{App, Assets, Context, Wry};

/// The page that measures the web view alone. The screens never ask for it.
const EMPTY_PAGE: &str = "/empty.html";

/// Whether the page asks for a file as it starts. The parts of its program that are opened late have names of their own,
/// which `dx` gives them.
fn is_asked_for_at_once(name: &str) -> bool {
    let file = name.rsplit('/').next().unwrap_or(name);
    name != EMPTY_PAGE && !file.starts_with("module_") && !file.starts_with("chunk_")
}

/// One file that is being unpacked. `None` when it cannot be.
type Unpacking = JoinHandle<Option<Vec<u8>>>;

struct UnpackedScreens {
    packed: Arc<dyn Assets<Wry>>,
    /// By the file's name. Each is handed over once, and a page that loads again waits as Tauri has it.
    first: Mutex<HashMap<String, Unpacking>>,
}

impl UnpackedScreens {
    /// Starts on every file the page asks for at once, each on a thread of its own. There are four.
    fn start(packed: Box<dyn Assets<Wry>>) -> Self {
        let packed: Arc<dyn Assets<Wry>> = Arc::from(packed);
        let names: Vec<String> = packed.iter().map(|(name, _)| name.into_owned()).collect();
        let names = names.into_iter().filter(|name| is_asked_for_at_once(name));
        let first = names.filter_map(|name| {
            let (packed, key) = (Arc::clone(&packed), AssetKey::from(name.as_str()));
            let unpack = move || packed.get(&key).map(Cow::into_owned);
            // With no thread to be had, the file is unpacked when it is asked for.
            let unpacking = thread::Builder::new().name("unpack".to_owned()).spawn(unpack);
            Some((name, unpacking.ok()?))
        });
        let first = Mutex::new(first.collect());
        Self { packed, first }
    }

    fn take(&self, key: &AssetKey) -> Option<Vec<u8>> {
        let unpacking = {
            // Nothing under this lock can leave the map half written.
            let mut first = self.first.lock().unwrap_or_else(PoisonError::into_inner);
            first.remove(key.as_ref())
        };
        unpacking?.join().ok().flatten()
    }
}

/// Holds the place while the real ones are taken out of the context.
struct NoScreens;

impl Assets<Wry> for NoScreens {
    fn get(&self, _: &AssetKey) -> Option<Cow<'_, [u8]>> {
        None
    }

    fn iter(&self) -> Box<AssetsIter<'_>> {
        Box::new(std::iter::empty())
    }

    fn csp_hashes(&self, _: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
        Box::new(std::iter::empty())
    }
}

/// Puts the unpacking in front of what the program holds.
pub fn unpack_early(context: &mut Context<Wry>) {
    let packed = context.set_assets(Box::new(NoScreens));
    context.set_assets(Box::new(UnpackedScreens::start(packed)));
}

impl Assets<Wry> for UnpackedScreens {
    fn setup(&self, app: &App<Wry>) {
        self.packed.setup(app);
    }

    fn get(&self, key: &AssetKey) -> Option<Cow<'_, [u8]>> {
        self.take(key).map(Cow::Owned).or_else(|| self.packed.get(key))
    }

    fn iter(&self) -> Box<AssetsIter<'_>> {
        self.packed.iter()
    }

    fn csp_hashes(&self, html_path: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
        self.packed.csp_hashes(html_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// The empty page, a late part and two files, and how often one was unpacked.
    struct Packed(Arc<AtomicU32>);

    impl Assets<Wry> for Packed {
        fn get(&self, key: &AssetKey) -> Option<Cow<'_, [u8]>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            match key.as_ref() {
                "/index.html" => Some(Cow::Borrowed(b"page")),
                "/assets/app.wasm" => Some(Cow::Borrowed(b"program")),
                _ => None,
            }
        }

        fn iter(&self) -> Box<AssetsIter<'_>> {
            let files: [(&str, &[u8]); 4] = [
                ("/index.html", b"p"),
                ("/assets/app.wasm", b"w"),
                (EMPTY_PAGE, b"e"),
                ("/assets/module_0_draw.wasm", b"m"),
            ];
            Box::new(
                files
                    .into_iter()
                    .map(|(name, bytes)| (Cow::Borrowed(name), Cow::Borrowed(bytes))),
            )
        }

        fn csp_hashes(&self, _: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
            Box::new(std::iter::empty())
        }
    }

    #[test]
    fn each_file_is_unpacked_before_it_is_asked_for_and_again_for_a_page_that_loads_again() {
        let unpacked = Arc::new(AtomicU32::new(0));
        let screens = UnpackedScreens::start(Box::new(Packed(Arc::clone(&unpacked))));
        // The name a page asks by has no slash in front.
        let program = AssetKey::from("assets/app.wasm");
        assert_eq!(screens.get(&program).as_deref(), Some(b"program".as_slice()));
        assert_eq!(
            screens.get(&"index.html".into()).as_deref(),
            Some(b"page".as_slice())
        );
        assert_eq!(
            unpacked.load(Ordering::Relaxed),
            2,
            "both before they were asked for"
        );
        assert_eq!(screens.get(&program).as_deref(), Some(b"program".as_slice()));
        assert_eq!(unpacked.load(Ordering::Relaxed), 3);
        assert!(screens.get(&"no-such-file".into()).is_none());
    }
}
