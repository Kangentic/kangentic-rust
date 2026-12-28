//! The fonts the terminal's font setting offers: the installed ones whose letters are all one width.
//!
//! The browser lists fonts and does not say which are fixed width. So a narrow text, a wide one and a run of
//! spaces are measured in each. The spaces keep out a symbol font, whose letters share a width.

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use indexmap::IndexSet;
use kangentic_i18n::compare_text;
use kangentic_shared_domain::js;

const NARROW_SAMPLE: &str = "iiiiiiiiii";
const WIDE_SAMPLE: &str = "MMMMMMMMMM";
const SPACE_SAMPLE: &str = "          ";

/// Two texts in one fixed-width font differ by rounding at most.
const SAME_WIDTH_TOLERANCE_PX: f64 = 0.5;

/// Tried in order, for the one a font that cannot draw Latin letters falls back to.
const PROPORTIONAL_FALLBACKS: [&str; 2] = ["serif", "sans-serif"];

/// How long measuring may hold the window's thread before it lets others in.
const MEASURE_SLICE_BUDGET_MS: f64 = 6.0;

/// The size the texts are measured at.
pub const MEASURE_FONT_SIZE_PX: u32 = 32;

/// Why the fonts could not be listed or measured.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FontError(pub String);

/// What the window's page can do with fonts.
pub trait LocalFonts {
    /// The family of every installed font face, so a family comes more than once.
    fn families(&self) -> impl Future<Output = Result<Vec<String>, FontError>>;
    /// The width in pixels of `text` at [`MEASURE_FONT_SIZE_PX`] in a CSS `font-family` list.
    fn text_width(&self, text: &str, font_family: &str) -> Result<f64, FontError>;
    /// Lets the window do other work.
    fn pause(&self) -> impl Future<Output = ()>;
    /// Milliseconds on a clock that never goes back.
    fn now(&self) -> f64;
}

fn quote_font_family(family: &str) -> String {
    format!("\"{}\"", family.replace('\\', "\\\\").replace('"', "\\\""))
}

fn measures_fixed_width(fonts: &impl LocalFonts, font_family: &str) -> Result<bool, FontError> {
    let narrow = fonts.text_width(NARROW_SAMPLE, font_family)?;
    if narrow <= 0.0 {
        return Ok(false);
    }
    let wide = fonts.text_width(WIDE_SAMPLE, font_family)?;
    if (narrow - wide).abs() >= SAME_WIDTH_TOLERANCE_PX {
        return Ok(false);
    }
    let space = fonts.text_width(SPACE_SAMPLE, font_family)?;
    Ok((narrow - space).abs() < SAME_WIDTH_TOLERANCE_PX)
}

/// The installed fixed-width families, each once and sorted. It is every family when none is fixed width, or
/// when the page has no proportional font to tell them apart with.
pub async fn list_monospace_font_families(
    fonts: &impl LocalFonts,
) -> Result<Vec<String>, FontError> {
    let families: IndexSet<String> = fonts.families().await?.into_iter().collect();
    let mut families: Vec<String> = families
        .into_iter()
        .filter(|family| !js::trim(family).is_empty())
        .collect();
    families.sort_by(|left, right| compare_text(left, right));

    let mut fallback = None;
    for candidate in PROPORTIONAL_FALLBACKS {
        if !measures_fixed_width(fonts, candidate)? {
            fallback = Some(candidate);
            break;
        }
    }
    let Some(fallback) = fallback else {
        return Ok(families);
    };

    let mut monospace = Vec::new();
    let mut slice_started_at = fonts.now();
    for family in &families {
        if fonts.now() - slice_started_at >= MEASURE_SLICE_BUDGET_MS {
            fonts.pause().await;
            slice_started_at = fonts.now();
        }
        if measures_fixed_width(fonts, &format!("{}, {fallback}", quote_font_family(family)))? {
            monospace.push(family.clone());
        }
    }
    Ok(if monospace.is_empty() {
        families
    } else {
        monospace
    })
}

type Asked = Shared<LocalBoxFuture<'static, Vec<String>>>;

/// The list for one window. It is asked for once and kept, because fonts are not installed while a window is
/// open. A failed or empty answer is not kept, so the next ask tries again.
pub struct LocalFontList<Fonts> {
    fonts: Rc<Fonts>,
    kept: Rc<RefCell<Option<Asked>>>,
}

impl<Fonts: LocalFonts + 'static> LocalFontList<Fonts> {
    pub fn new(fonts: Fonts) -> Self {
        Self {
            fonts: Rc::new(fonts),
            kept: Rc::default(),
        }
    }

    /// The families, or none when they could not be listed. Those who ask at the same time share one ask.
    /// Nothing is asked of the browser until the answer is awaited.
    pub fn list(&self) -> impl Future<Output = Vec<String>> + use<Fonts> {
        self.kept
            .borrow_mut()
            .get_or_insert_with(|| {
                let (fonts, kept) = (Rc::clone(&self.fonts), Rc::clone(&self.kept));
                async move {
                    let families = list_monospace_font_families(&*fonts)
                        .await
                        .unwrap_or_default();
                    if families.is_empty() {
                        let forgotten = kept.borrow_mut().take();
                        drop(forgotten);
                    }
                    families
                }
                .boxed_local()
                .shared()
            })
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::HashMap;

    use futures_util::future::join_all;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    use super::*;

    #[derive(Default)]
    struct FakeFonts {
        answers: Vec<Option<Vec<String>>>,
        /// The widths of the three texts by font list. `None` cannot be measured.
        widths: HashMap<String, Option<[f64; 3]>>,
        clock_step: f64,
        clock: Cell<f64>,
        queries: Rc<Cell<usize>>,
        pauses: Cell<u32>,
        measured: RefCell<Vec<String>>,
    }

    impl LocalFonts for FakeFonts {
        async fn families(&self) -> Result<Vec<String>, FontError> {
            let query = self.queries.get();
            self.queries.set(query + 1);
            self.answers[query.min(self.answers.len() - 1)]
                .clone()
                .ok_or_else(|| FontError("denied".to_owned()))
        }

        fn text_width(&self, text: &str, font_family: &str) -> Result<f64, FontError> {
            self.measured
                .borrow_mut()
                .push(format!("{text} {font_family}"));
            let face = self
                .widths
                .get(font_family)
                .copied()
                .unwrap_or(Some([40.0, 160.0, 50.0]));
            let [narrow, wide, space] = face.ok_or_else(|| FontError("no canvas".to_owned()))?;
            Ok(match text.as_bytes()[0] {
                b'i' => narrow,
                b'M' => wide,
                _ => space,
            })
        }

        async fn pause(&self) {
            self.pauses.set(self.pauses.get() + 1);
        }

        fn now(&self) -> f64 {
            self.clock.set(self.clock.get() + self.clock_step);
            self.clock.get()
        }
    }

    #[test]
    fn lists_the_originals_families() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "monospace-font-families") {
            let fonts = FakeFonts {
                answers: vec![case.argument(0)],
                widths: case.argument(1),
                clock_step: case.argument(2),
                ..FakeFonts::default()
            };
            let listed = list_monospace_font_families(&fonts).now_or_never().unwrap();
            case.assert_result(&listed.map(|listed| {
                json!({ "listed": listed, "yields": fonts.pauses.get(), "measured": *fonts.measured.borrow() })
            }));
        }
    }

    #[test]
    fn keeps_a_good_answer_and_asks_again_after_a_bad_one() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "local-font-list") {
            let queries = Rc::default();
            let list = LocalFontList::new(FakeFonts {
                answers: case.argument(0),
                widths: HashMap::from([("\"Consolas\", serif".to_owned(), Some([100.0; 3]))]),
                queries: Rc::clone(&queries),
                ..FakeFonts::default()
            });
            let rounds: Vec<_> = case
                .argument::<Vec<usize>>(1)
                .into_iter()
                .map(|callers| {
                    join_all((0..callers).map(|_| list.list()))
                        .now_or_never()
                        .unwrap()
                })
                .collect();
            case.assert_returns(&json!({ "rounds": rounds, "queries": queries.get() }));
        }
    }
}
