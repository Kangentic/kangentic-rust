//! What the main window shows: its elements, its stores, its React tree and pictures of it.

use kangentic_browser_cdp::selector::QueryAllFields;
use kangentic_browser_cdp::{
    DEFAULT_INLINE_BYTE_CEILING, DriverError, ElementScreenshot, ImageFormat, PageDriver,
    ScreenshotOptions, Started,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde_json::{Value, json};

use super::app::MainWindow;
use super::ask::{Answer, Ask};
use super::inspector::Inspector;
use super::logs::newest;
use crate::loose::in_words;
use crate::reply::{Reply, Unexpected};

const READ_RENDERER_STATE: &str = "(() => {
      const builder = window.__kangenticPreviewSnapshot;
      if (typeof builder !== 'function') return null;
      try {
        return builder();
      } catch (error) {
        return { error: String(error) };
      }
    })()";

/// How long ago a change of the page may be when the caller does not say.
const DEFAULT_MUTATIONS_MS: f64 = 5_000.0;

/// Runs an expression of the server's own. What the page throws is the answer.
pub(super) async fn evaluate(page: &PageDriver, expression: &str) -> Result<Value, Reply> {
    let value = page.evaluate(expression, Default::default()).await;
    value.map_err(|error| Reply::error(500, "evaluate-failed", &error.0))
}

/// `JSON.stringify(text)`
pub(super) fn quoted(text: &str) -> String {
    js::stringify(&Value::from(text))
}

/// `captureOwnWindow(window, capture)`. The first capture of a minimized window can miss, and wakes it for
/// the second.
pub(super) async fn capture_own_window<Captured: Send + 'static>(
    window: &MainWindow,
    capture: impl Fn() -> Started<Result<Captured, DriverError>>,
) -> Result<Captured, DriverError> {
    let first = capture().await;
    let missed = matches!(
        first,
        Err(DriverError::ScreenshotNotComposited(_) | DriverError::PageNotAnswering(_))
    );
    let surface = &window.surface;
    let is_minimized = || surface.window().is_some_and(|state| state.minimized);
    if missed && !surface.is_destroyed() && is_minimized() {
        capture().await
    } else {
        first
    }
}

fn no_element(selector: &str) -> Reply {
    Reply::error(
        404,
        "selector-not-found",
        &format!("No element matched {selector}."),
    )
}

/// The format, quality and budget a request asks for.
///
/// The original hands any other format to Chromium, which also draws a `webp`. The driver here has two.
fn screenshot_options(ask: &Ask, default: ImageFormat) -> Result<ScreenshotOptions, Reply> {
    let format = match ask.parameter("format").as_deref() {
        None => default,
        Some("png") => ImageFormat::Png,
        Some("jpeg") => ImageFormat::Jpeg,
        Some(other) => {
            let detail = format!("A screenshot is a png or a jpeg, not {}.", quoted(other));
            return Err(Reply::error(500, "screenshot-failed", &detail));
        }
    };
    let whole = |text: String| js::parse_int(&text).filter(|number| number.is_finite());
    let kilobytes = ask.parameter("maxKb");
    // A bug of the original: with both given, `maxBytes` counts in kilobytes too.
    let unit = if kilobytes.is_some() { 1024 } else { 1 };
    let limit = ask.parameter("maxBytes").or(kilobytes).and_then(whole);
    Ok(ScreenshotOptions {
        surface: None,
        format,
        quality: ask
            .text("quality")
            .and_then(whole)
            .map(|quality| quality as i64),
        max_bytes: (limit.filter(|limit| *limit > 0.0))
            .map(|limit| (limit as u64).saturating_mul(unit)),
        inline_ceiling: DEFAULT_INLINE_BYTE_CEILING,
    })
}

impl Inspector {
    /// `GET /renderer-state`
    pub(super) async fn renderer_state(&self) -> Answer {
        let window = self.window()?;
        let state = evaluate(&window.page, READ_RENDERER_STATE).await?;
        if state.is_null() {
            let detail = "window.__kangenticPreviewSnapshot is not installed yet.";
            return Err(Reply::error(503, "mirror-not-installed", detail));
        }
        Ok(Reply::ok(&state))
    }

    /// `GET /store-state?store=&path=`
    pub(super) async fn store_state(&self, ask: &Ask) -> Answer {
        let Some(store) = ask.text("store") else {
            let detail = "store query parameter is required.";
            return Err(Reply::error(400, "missing-store", detail));
        };
        if store == "detailOwners" {
            return Ok(Reply::ok(
                &json!({ "store": store, "value": self.app.detail_owners() }),
            ));
        }
        let path = ask.parameter("path").unwrap_or_default();
        let window = self.window()?;
        let expression = format!(
            "(() => {{
      const reader = window.__kangenticPreviewStoreState;
      if (typeof reader !== 'function') return null;
      try {{
        return reader({}, {});
      }} catch (error) {{
        return {{ __error: String(error) }};
      }}
    }})()",
            quoted(&store),
            quoted(&path)
        );
        let state = evaluate(&window.page, &expression).await?;
        if state.is_null() {
            let detail = "window.__kangenticPreviewStoreState is not installed yet.";
            return Err(Reply::error(503, "mirror-not-installed", detail));
        }
        if let Some(error) = state.get("__error") {
            let detail = in_words(Some(error));
            return Err(Reply::error(500, "store-read-failed", &detail));
        }
        Ok(Reply::ok(&state))
    }

    /// `GET /console`
    pub(super) fn console(&self, ask: &Ask) -> Answer {
        let Some(window) = self.app.main_window() else {
            return Ok(Reply::ok(&json!([])));
        };
        let (since, level) = (ask.text("since"), ask.text("level"));
        let level = level.filter(|level| level != "all");
        let mut entries = Vec::new();
        for entry in window.page.console_entries() {
            let entry = serde_json::to_value(entry).map_err(Unexpected::from)?;
            let member = |name: &str| entry[name].as_str().unwrap_or_default();
            let is_old = |since: &String| js::compare_units(member("ts"), since).is_lt();
            if !since.as_ref().is_some_and(is_old)
                && level
                    .as_deref()
                    .is_none_or(|level| member("level") == level)
            {
                entries.push(entry);
            }
        }
        let limit = ask.limit("limit", 100, 500) as usize;
        Ok(Reply::ok(&newest(&entries, limit)))
    }
}

/// `GET /screenshot`
pub(super) async fn screenshot(window: &MainWindow, ask: &Ask) -> Answer {
    let full_page = ask.is_true("fullPage");
    let mut options = screenshot_options(ask, ImageFormat::Jpeg)?;
    if options.format == ImageFormat::Jpeg && ask.text("quality").is_none() {
        options.quality = Some(if full_page { 75 } else { 80 });
    }
    let shot = capture_own_window(window, || window.page.screenshot(full_page, options)).await?;
    let Some(shot) = shot else {
        let detail = "Page.captureScreenshot returned no data.";
        return Err(Reply::error(500, "screenshot-failed", detail));
    };
    Ok(Reply::ok(&shot))
}

/// `GET /screenshot-element`
pub(super) async fn screenshot_element(window: &MainWindow, ask: &Ask) -> Answer {
    let selector = ask.selector()?;
    let options = screenshot_options(ask, ImageFormat::Png)?;
    let capture = || window.page.screenshot_element(&selector, options);
    match capture_own_window(window, capture).await? {
        ElementScreenshot::Taken(shot) => Ok(Reply::ok(&shot)),
        ElementScreenshot::SelectorNotFound => Err(no_element(&selector)),
        ElementScreenshot::NoImage => {
            let detail = "Element clip capture returned no data.";
            Err(Reply::error(500, "screenshot-failed", detail))
        }
    }
}

/// `GET /dom`
pub(super) async fn dom(page: &PageDriver, ask: &Ask) -> Answer {
    let selector = ask
        .parameter("selector")
        .unwrap_or_else(|| "html".to_owned());
    let Some(node) = page.resolve_selector(&selector).await? else {
        return Err(no_element(&selector));
    };
    let Some(html) = page.outer_html_of(node).await? else {
        return Err(no_element(&selector));
    };
    let mut answer = json!({ "selector": selector, "outerHTML": html });
    if ask.is_true("includeBox") {
        let model = page.bounding_box_of(node).await;
        answer["box"] = match model.as_ref().map(|model| model.content.as_slice()) {
            Some(&[x0, y0, x1, y1, x2, y2, x3, y3, ..]) => {
                let least = |sides: [f64; 4]| sides.into_iter().fold(f64::INFINITY, f64::min);
                let most = |sides: [f64; 4]| sides.into_iter().fold(f64::NEG_INFINITY, f64::max);
                let (across, down) = ([x0, x1, x2, x3], [y0, y1, y2, y3]);
                json!({
                    "x": Number::new(least(across)),
                    "y": Number::new(least(down)),
                    "width": Number::new(most(across) - least(across)),
                    "height": Number::new(most(down) - least(down)),
                })
            }
            _ => Value::Null,
        };
    }
    Ok(Reply::ok(&answer))
}

/// `GET /computed-style`
pub(super) async fn computed_style(page: &PageDriver, ask: &Ask) -> Answer {
    let selector = ask.selector()?;
    let Some(style) = page.computed_style(&selector).await? else {
        return Err(no_element(&selector));
    };
    Ok(Reply::ok(
        &json!({ "selector": selector, "computedStyle": style }),
    ))
}

/// `GET /bounding-box`
pub(super) async fn bounding_box(page: &PageDriver, ask: &Ask) -> Answer {
    let selector = ask.selector()?;
    let Some(model) = page.bounding_box(&selector).await? else {
        return Err(no_element(&selector));
    };
    let mut answer = json!({ "selector": selector });
    if let Ok(Value::Object(model)) = serde_json::to_value(model) {
        for (name, value) in model {
            answer[name] = value;
        }
    }
    Ok(Reply::ok(&answer))
}

/// `GET /query-all`
pub(super) async fn query_all(page: &PageDriver, ask: &Ask) -> Answer {
    let fields = QueryAllFields {
        include_html: ask.is_true("includeHtml"),
        include_attributes: true,
        limit: 0,
        html_max_chars: 1024,
    };
    measure_all(page, ask, fields).await
}

/// `GET /bounding-box-all`
pub(super) async fn bounding_box_all(page: &PageDriver, ask: &Ask) -> Answer {
    let fields = QueryAllFields {
        include_html: false,
        include_attributes: false,
        limit: 0,
        html_max_chars: 0,
    };
    measure_all(page, ask, fields).await
}

async fn measure_all(page: &PageDriver, ask: &Ask, mut fields: QueryAllFields) -> Answer {
    let selector = ask.selector()?;
    fields.limit = ask.limit("limit", 100, 1000);
    let found = page.query_all(&selector, &fields).await;
    let found = found.map_err(|error| Reply::error(500, "evaluate-failed", &error.0))?;
    if found.is_null() {
        let detail = "query-all returned no result.";
        return Err(Reply::error(500, "query-failed", detail));
    }
    Ok(Reply::ok(&found))
}

/// `GET /accessibility-tree`
pub(super) async fn accessibility_tree(page: &PageDriver) -> Answer {
    let tree = page
        .accessibility_tree()
        .await
        .filter(|tree| !tree.is_null());
    Ok(Reply::ok(&tree.unwrap_or_else(|| json!({ "nodes": [] }))))
}

/// `GET /react-component`
pub(super) async fn react_component(page: &PageDriver, ask: &Ask) -> Answer {
    let expression = format!(
        "(() => {{
      const bridge = window.__kangenticPreviewReact;
      if (!bridge || typeof bridge.query !== 'function') return null;
      try {{
        return bridge.query({});
      }} catch (error) {{
        return {{ error: String(error) }};
      }}
    }})()",
        quoted(&ask.selector()?)
    );
    let component = evaluate(page, &expression).await?;
    if component.is_null() {
        let detail = "window.__kangenticPreviewReact is not installed yet.";
        return Err(Reply::error(503, "react-bridge-not-installed", detail));
    }
    Ok(Reply::ok(&component))
}

/// `GET /react-tree`
pub(super) async fn react_tree(page: &PageDriver, ask: &Ask) -> Answer {
    let root = ask
        .parameter("rootSelector")
        .unwrap_or_else(|| "body".to_owned());
    let expression = format!(
        "(() => {{
      const bridge = window.__kangenticPreviewReact;
      if (!bridge || typeof bridge.tree !== 'function') return null;
      return bridge.tree({}, {});
    }})()",
        quoted(&root),
        ask.limit("maxDepth", 6, 20)
    );
    Ok(Reply::ok(&evaluate(page, &expression).await?))
}

/// `GET /react-recent-renders`
pub(super) async fn react_recent_renders(page: &PageDriver, ask: &Ask) -> Answer {
    let expression = format!(
        "(() => {{
      const bridge = window.__kangenticPreviewReact;
      if (!bridge || typeof bridge.recentRenders !== 'function') return [];
      return bridge.recentRenders({});
    }})()",
        ask.limit("limit", 50, 100)
    );
    list(page, &expression).await
}

/// `GET /mutations`
pub(super) async fn mutations(page: &PageDriver, ask: &Ask) -> Answer {
    let since_ms = ask
        .parameter("sinceMs")
        .and_then(|text| js::parse_int(&text));
    let since_ms = since_ms.filter(|since_ms| since_ms.is_finite());
    let expression = format!(
        "(() => {{
      const bridge = window.__kangenticPreviewMutations;
      if (typeof bridge !== 'function') return [];
      return bridge({});
    }})()",
        Number::new(since_ms.unwrap_or(DEFAULT_MUTATIONS_MS))
    );
    list(page, &expression).await
}

async fn list(page: &PageDriver, expression: &str) -> Answer {
    let found = evaluate(page, expression).await?;
    Ok(Reply::ok(&if found.is_null() { json!([]) } else { found }))
}
