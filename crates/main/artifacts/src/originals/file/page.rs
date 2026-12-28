//! The page a file is shown with, and the card in place of what nothing can draw.

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_shared_domain::js::{round, to_fixed};

use crate::js::cut;

const PAGE_STYLE: &str = concat!(
    r#"html,body{margin:0;background:#fff;color:#1f2328}"#,
    r#"body{font:14px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif}"#,
    r#".center{display:flex;justify-content:center}"#,
    r#"img,video{max-width:100%;height:auto;display:block}"#,
    r#"embed{width:100%;height:100vh;border:0}"#,
    r#".media{height:100vh;display:flex;align-items:center;justify-content:center;background:#000}"#,
    r#".media video{max-width:100%;max-height:100vh;width:auto;height:auto}"#,
    r#".media .card{background:#fff}"#,
    r#"body:has(>audio){padding:48px 0}"#,
    r#"audio{width:min(560px,100%);margin:0 auto;display:block}"#,
    r#".link{padding:48px;color:#333}"#,
    r#".text{margin:0;padding:24px;font:13px/1.5 ui-monospace,"Cascadia Code",Consolas,monospace;white-space:pre-wrap;word-break:break-word;tab-size:4}"#,
    r#".doc{max-width:860px;margin:0 auto;padding:32px 40px}"#,
    r#".doc pre{background:#f6f8fa;padding:12px;border-radius:6px;overflow:auto}"#,
    r#".doc code{font-family:ui-monospace,"Cascadia Code",Consolas,monospace;font-size:90%}"#,
    r#".doc table,.grid{border-collapse:collapse}"#,
    r#".doc th,.doc td,.grid th,.grid td{border:1px solid #d0d7de;padding:4px 10px;text-align:left;vertical-align:top}"#,
    r#".doc img{max-width:100%}"#,
    r#"body:has(>.grid){padding-bottom:16px}"#,
    r#".grid{margin:16px 16px 0;font-size:13px}"#,
    r#".grid th{background:#f6f8fa;font-weight:600}"#,
    r#".more{padding:16px 16px 0;color:#656d76;font-size:12px}"#,
    r#".nb .cell{margin:0 0 16px}"#,
    r#".nb .code{display:flex;gap:8px}"#,
    r#".nb .prompt{flex:none;width:48px;text-align:right;color:#656d76;font:12px/1.5 ui-monospace,Consolas,monospace;padding-top:12px}"#,
    r#".nb .body{flex:1;min-width:0}"#,
    r#".nb .src{margin:0}"#,
    r#".nb .out{margin:8px 0 0;padding:4px 12px;background:none;white-space:pre-wrap}"#,
    r#".nb .err{background:#fff0f0;color:#82071e}"#,
    r#".nb .out-img{display:block;margin-top:8px;max-width:100%}"#,
    r#".nb .out-html{margin-top:8px;overflow:auto}"#,
    r#".office .sheet-wrap{overflow:auto;margin:0 0 16px}"#,
    r#".office.xlsx{max-width:none}"#,
    r#".office .notes{margin:12px 0;padding:8px 12px;background:#f6f8fa;border-radius:6px;color:#57606a;font-size:13px}"#,
    r#".office hr{border:0;border-top:1px solid #d0d7de;margin:32px 0}"#,
    r#".office img{max-width:100%}"#,
    r#"body:has(>.card:not([hidden])),.center:has(>.card:not([hidden])){padding:64px 0}"#,
    r#".card{margin:0 auto;width:min(360px,calc(100% - 32px));display:flex;gap:16px;align-items:center;padding:20px;border:1px solid #d0d7de;border-radius:10px}"#,
    r#".sheet{flex:none;width:48px;height:60px;border:2px solid #8c959f;border-radius:4px;display:flex;align-items:flex-end;justify-content:center;padding-bottom:6px;box-sizing:border-box;font:600 10px/1 system-ui,sans-serif;color:#57606a;text-transform:uppercase}"#,
    r#".facts{min-width:0}"#,
    r#".name{font-weight:600;overflow-wrap:anywhere}"#,
    r#".size{color:#656d76;font-size:12px}"#,
    r#"[hidden]{display:none!important}"#,
);

/// `wrapperPage(title, body)`
#[must_use]
pub fn wrapper_page(title: &str, body: &str) -> Vec<u8> {
    let title = escape_html(title);
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\">\n<title>{title}</title>\n<style>{PAGE_STYLE}</style>\n</head><body>\n{body}\n</body></html>\n"
    )
    .into_bytes()
}

/// `1.5 KB`
#[must_use]
pub fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a file of 2^53 bytes is larger than any disk"
    )]
    let mut value = bytes as f64 / 1024.0;
    let mut unit = "KB";
    for larger in ["MB", "GB"] {
        if round(value) < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = larger;
    }
    let shown = if value >= 10.0 {
        round(value).to_string()
    } else {
        to_fixed(value, 1)
    };
    format!("{shown} {unit}")
}

/// A sheet with the file's type on it, its name and its size.
pub(super) fn file_card(platform: Platform, file_name: &str, bytes: u64, hidden: bool) -> String {
    let extension = platform.extname(file_name);
    let extension = match extension.strip_prefix('.').unwrap_or(extension) {
        "" => "file".into(),
        shown => cut(shown, 5),
    };
    format!(
        r#"<div class="card" id="file-card"{hidden}><div class="sheet">{sheet}</div><div class="facts"><div class="name">{name}</div><div class="size">{size}</div></div></div>"#,
        hidden = if hidden { " hidden" } else { "" },
        sheet = escape_html(&extension),
        name = escape_html(file_name),
        size = format_file_size(bytes),
    )
}

/// What a picture, a video or a sound does when the browser cannot play it: it gives way to the card.
pub(super) const SHOW_CARD: &str =
    "this.remove();document.getElementById('file-card').hidden=false";
