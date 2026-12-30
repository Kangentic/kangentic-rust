//! A window of its own asks for itself whether the graphics card may draw terminals, and draws them as text when it may not.
use serde_json::json;

use crate::app::mock_page;
use crate::expect::poll;
use crate::page::Open;
use crate::runner::File;
use crate::steps::{from_script, set_timeout};

pub const FILE: File = File::free(&[(
    "a pop-out page keeps terminals on the DOM renderer with no retry when the status says WebGL is off",
    keeps_terminals_as_text,
)]);

const NO_GRAPHICS: &str = "
  window.__mockGpuWebglAvailable = false;
  window.__mockGpuWebglFeatureStatus = 'disabled_off';
";

/// Gives the page's own code a made-up terminal, says how it would draw it, and takes the terminal away again.
const DRAW_A_TERMINAL: &str = "() => {
  const modules = window.__kangenticTestModules;
  if (!modules) throw new Error('window.__kangenticTestModules not exposed');
  const module = modules.terminalWebgl;
  let addonsCreated = 0;
  const key = `popout-webgl-off-${Math.random().toString(36).slice(2, 8)}`;
  const detach = module.attachWebglRenderer({ loadAddon: () => undefined }, key, {
    createAddon: () => {
      addonsCreated += 1;
      return { onContextLoss: () => ({ dispose: () => undefined }), dispose: () => undefined };
    },
  });
  const status = module.getTerminalRendererReport()[key];
  const result = { renderer: status.renderer, retryArmed: status.retryArmed, addonsCreated };
  detach();
  return result;
}";

/// The browser itself could draw with the graphics card here. So only what the core says can keep the page from it.
fn keeps_terminals_as_text() {
    set_timeout(45_000);
    let how = Open {
        size: Some((1280, 800)),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[NO_GRAPHICS]);
    let port = from_script("PLAYWRIGHT_VITE_PORT");
    page.goto(&format!("http://localhost:{port}#stats"));
    poll(|| page.evaluate("() => document.title"))
        .timeout(15_000)
        .to_be("Usage Statistics");

    // The answer of the core may come after the first looks.
    poll(|| page.evaluate(DRAW_A_TERMINAL))
        .timeout(10_000)
        .to_be(json!({ "renderer": "dom", "retryArmed": false, "addonsCreated": 0 }));
}
