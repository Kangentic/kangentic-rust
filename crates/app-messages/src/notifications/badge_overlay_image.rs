//! `badge-overlay-image.ts`: the count that Windows lays over the app's button on the taskbar.
//!
//! The main window's page draws it, so what draws it stays a script of that page.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;

use crate::app::Failure;

pub const BADGE_FILL: &str = "#e81123";

/// `overlayLabel`: `None` means no overlay.
#[must_use]
pub fn overlay_label(count: usize) -> Option<String> {
    match count {
        0 => None,
        1..=9 => Some(count.to_string()),
        _ => Some("9+".to_owned()),
    }
}

/// `overlayDrawScript`: what a page runs to draw a label. It gives the picture for the plain and for the double
/// scale, each as a `data:` address.
#[must_use]
pub fn overlay_draw_script(label: &str) -> String {
    let is_wide = label.encode_utf16().count() > 1;
    let shape = if is_wide {
        "context.roundRect(0.5, 2, 15, 12, 6);"
    } else {
        "context.arc(8, 8, 7.5, 0, Math.PI * 2);"
    };
    let font_size = if is_wide { "9.5" } else { "11" };
    let baseline = if is_wide { "11.3" } else { "12" };
    let label = serde_json::Value::from(label);
    format!(
        r#"(() => {{
    const draw = (size) => {{
      const canvas = document.createElement('canvas');
      canvas.width = size;
      canvas.height = size;
      const context = canvas.getContext('2d');
      context.scale(size / 16, size / 16);
      context.fillStyle = "{BADGE_FILL}";
      context.beginPath();
      {shape}
      context.fill();
      context.fillStyle = '#ffffff';
      context.font = '700 {font_size}px "Segoe UI", sans-serif';
      context.textAlign = 'center';
      context.textBaseline = 'alphabetic';
      context.fillText({label}, 8, {baseline});
      return canvas.toDataURL('image/png');
    }};
    return [draw(16), draw(32)];
  }})()"#
    )
}

/// A picture as two `data:` addresses, for the plain and for the double scale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayImage {
    pub standard: String,
    pub double: String,
}

/// Runs [`overlay_draw_script`] in a page.
pub trait DrawingPage {
    /// `webContents.executeJavaScript(script)`
    fn draw(&self, script: String) -> LocalBoxFuture<'static, Result<OverlayImage, Failure>>;
}

/// `overlayImages`: each label is drawn once.
#[derive(Debug, Clone, Default)]
pub struct OverlayImages(Rc<RefCell<HashMap<String, Rc<OverlayImage>>>>);

impl OverlayImages {
    /// `loadOverlayImage`. The drawing starts with this call.
    pub fn load(
        &self,
        page: &(impl DrawingPage + ?Sized),
        label: &str,
    ) -> LocalBoxFuture<'static, Result<Rc<OverlayImage>, Failure>> {
        let known = self.0.borrow().get(label).cloned();
        if let Some(image) = known {
            return Box::pin(std::future::ready(Ok(image)));
        }
        let drawing = page.draw(overlay_draw_script(label));
        let images = self.clone();
        let label = label.to_owned();
        Box::pin(async move {
            let image = Rc::new(drawing.await?);
            images.0.borrow_mut().insert(label, image.clone());
            Ok(image)
        })
    }
}
