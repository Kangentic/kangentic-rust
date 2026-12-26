//! A screen whose code is loaded when it is first opened: `utils/chunk-loader.ts`.
//!
//! The browser holds some 3 MB for each MB of the page's program, so the screens the original loads late are files of
//! their own in the page a package holds (`screens --small`). Every other page has them inside, and then
//! [`Chunk::is_loaded`] is true from the start and nothing waits. Which is it: the feature `split`.
//!
//! As in the original, a chunk that is there is drawn at once, and one that failed to load stays failed.

use std::sync::atomic::{AtomicBool, Ordering};

use dioxus::prelude::*;

#[cfg(feature = "split")]
#[doc(hidden)]
pub use wasm_split;

/// One screen, by the function that draws it from its properties.
pub struct Chunk<P: 'static> {
    code: Code<P>,
    is_loaded: AtomicBool,
}

enum Code<P: 'static> {
    /// It is part of the program.
    Inside(fn(P) -> Element),
    #[cfg(feature = "split")]
    File(wasm_split::LazyLoader<P, Element>),
}

impl<P: 'static> Chunk<P> {
    #[doc(hidden)]
    pub const fn inside(draw: fn(P) -> Element) -> Self {
        Self {
            code: Code::Inside(draw),
            is_loaded: AtomicBool::new(true),
        }
    }

    #[cfg(feature = "split")]
    #[doc(hidden)]
    pub const fn file(loader: wasm_split::LazyLoader<P, Element>) -> Self {
        Self {
            code: Code::File(loader),
            is_loaded: AtomicBool::new(false),
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.is_loaded.load(Ordering::Relaxed)
    }

    /// Loads it, once. Whether it is there then.
    pub async fn load(&'static self) -> bool {
        #[cfg(feature = "split")]
        if let Code::File(loader) = &self.code {
            let is_loaded = loader.load().await;
            self.is_loaded.store(is_loaded, Ordering::Relaxed);
        }
        self.is_loaded()
    }

    /// `None` while it is not there.
    fn draw(&'static self, given: P) -> Option<Element> {
        match &self.code {
            Code::Inside(draw) => Some(draw(given)),
            #[cfg(feature = "split")]
            Code::File(loader) if self.is_loaded() => loader.call(given).ok(),
            #[cfg(feature = "split")]
            Code::File(_) => None,
        }
    }
}

impl<P: 'static> PartialEq for &'static Chunk<P> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(*self, *other)
    }
}

/// The screen of a chunk, and `waits` until its code is there.
#[component]
pub fn Loaded<P: Clone + PartialEq + 'static>(chunk: &'static Chunk<P>, given: P, waits: Element) -> Element {
    let mut is_loaded = use_signal(|| chunk.is_loaded());
    use_hook(move || {
        if !chunk.is_loaded() {
            spawn(async move {
                if chunk.load().await {
                    is_loaded.set(true);
                }
            });
        }
    });
    if !is_loaded() {
        return waits;
    }
    chunk.draw(given).unwrap_or(waits)
}

/// `chunk!("graph", draw_graph: Properties)` is the [`Chunk`] drawn by that function of the same module, for a `static`.
/// The text names its file, so it is a name of its own.
#[cfg(not(feature = "split"))]
#[macro_export]
macro_rules! chunk {
    ($file:literal, $draw:ident: $given:ty) => {
        $crate::chunk_loader::Chunk::<$given>::inside($draw)
    };
}

/// `chunk!("graph", draw_graph: Properties)` is the [`Chunk`] drawn by that function of the same module, for a `static`.
/// The text names its file, so it is a name of its own.
// What `wasm_split::lazy_loader` writes, in the words of this edition. `dx` finds the parts by these names.
#[cfg(feature = "split")]
#[macro_export]
macro_rules! chunk {
    ($file:literal, $draw:ident: $given:ty) => {{
        use $crate::chunk_loader::wasm_split::{LazyLoader, LazySplitLoader};

        #[link(wasm_import_module = "./__wasm_split.js")]
        unsafe extern "C" {
            #[link_name = concat!("__wasm_split_load_", $file, "_0_draw")]
            fn load(done: unsafe extern "C" fn(*const ::std::ffi::c_void, bool), given: *const ::std::ffi::c_void);
            #[allow(improper_ctypes, reason = "both sides are this program")]
            #[link_name = concat!("__wasm_split_00___", $file, "___00_import_0_draw")]
            fn draw_from_file(given: $given) -> ::dioxus::prelude::Element;
        }

        #[allow(improper_ctypes_definitions, reason = "both sides are this program")]
        #[unsafe(export_name = concat!("__wasm_split_00___", $file, "___00_export_0_draw"))]
        extern "C" fn draw_in_file(given: $given) -> ::dioxus::prelude::Element {
            $draw(given)
        }

        ::std::thread_local! {
            // SAFETY: `dx` writes this function for the name above, and it calls back once.
            static LOADER: LazySplitLoader = unsafe { LazySplitLoader::new(load) };
        }

        // SAFETY: `dx` puts `draw_in_file` in the place of `draw_from_file`, and the two have one signature. The loader
        // calls it only once `LOADER` has loaded its file.
        $crate::chunk_loader::Chunk::<$given>::file(unsafe { LazyLoader::new(draw_from_file, &LOADER) })
    }};
}
