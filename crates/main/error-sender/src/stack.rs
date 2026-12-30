//! Reads the frames of a stack that is text.

use kangentic_analytics::analytics::error_reporting::SENTRY_STACK_FRAME_LIMIT;
use sentry::protocol::{Addr, Frame, Stacktrace};

/// Stands for a file that is not the app's.
const ELSEWHERE: &str = "elsewhere";

/// A stack as an error carries it: `\n    at <place>` for each frame, the innermost first. The server wants it the other way round.
/// WebKit writes `<function>@<place>` for each, and nothing else.
pub fn frames_of_text(stack: &str) -> Option<Stacktrace> {
    let lines = stack
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("at "));
    let mut frames: Vec<Frame> = lines.map(frame).collect();
    if frames.is_empty() {
        frames = stack.lines().filter_map(webkit_frame).collect();
    }
    // `before_send` knows a stack that was cut by this length.
    frames.truncate(SENTRY_STACK_FRAME_LIMIT);
    frames.reverse();
    (!frames.is_empty()).then(|| Stacktrace {
        frames,
        ..Stacktrace::default()
    })
}

/// `go@http://host/app.js:4:9`, or `<?>.wasm-function[12]@[wasm code]`, where the function has its number and no place.
fn webkit_frame(line: &str) -> Option<Frame> {
    let (function, place) = line.split_once('@')?;
    let is_name = |letter: char| letter.is_ascii_alphanumeric() || "_$.<>?[]-:".contains(letter);
    if !function.chars().all(is_name) {
        return None;
    }
    let mut frame = if place == "[wasm code]" {
        Frame {
            in_app: Some(true),
            ..Frame::default()
        }
    } else {
        frame(place)
    };
    frame.function = (!function.is_empty()).then(|| function.trim_start_matches("<?>.").to_owned());
    Some(frame)
}

/// `crates/main/core/src/lib.rs:7:5`, or `name (http://host/app.wasm:wasm-function[12]:0x1f)` in a page.
fn frame(line: &str) -> Frame {
    let with_name = line
        .strip_suffix(')')
        .and_then(|line| line.rsplit_once(" ("));
    let (function, place) = with_name.map_or((None, line), |(name, place)| (Some(name), place));
    let mut frame = Frame {
        function: function.map(str::to_owned),
        ..Frame::default()
    };
    if let Some((file, rest)) = place.split_once(":wasm-function[") {
        let address = rest
            .rsplit_once(":0x")
            .and_then(|(_, at)| u64::from_str_radix(at, 16).ok());
        frame.instruction_addr = address.map(Addr);
        // Counted from the start of the file.
        frame.addr_mode = Some("rel:0".to_owned());
        frame.package = Some(file_name(file).to_owned());
        frame.in_app = Some(true);
        return frame;
    }
    let numbers = place.rsplit_once(':').and_then(|(rest, column)| {
        let (file, line) = rest.rsplit_once(':')?;
        Some((file, line.parse().ok()?, column.parse().ok()?))
    });
    let file = match numbers {
        Some((file, line, column)) => {
            (frame.lineno, frame.colno) = (Some(line), Some(column));
            file
        }
        None => place,
    };
    let file = place_in_code(file);
    frame.in_app = Some(file.starts_with("crates/"));
    frame.filename = Some(file);
    frame
}

/// A file of the app by its path in the repository. A library's and one that the page loaded by its name, without the port
/// and the key of its address. Any other can be the user's.
fn place_in_code(file: &str) -> String {
    let file = file.replace('\\', "/");
    let name = file_name(&file);
    let is_loaded = file.contains("://") && !file.starts_with("file:");
    match file.rfind("crates/") {
        Some(at) if at == 0 || file[..at].ends_with('/') => file[at..].to_owned(),
        _ if is_loaded || name.ends_with(".rs") => name.to_owned(),
        _ => ELSEWHERE.to_owned(),
    }
}

fn file_name(path: &str) -> &str {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    path.rsplit('/').next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_in_the_code_is_a_frame_of_the_app() {
        let stack = "Error: Handled git failure: Error\n    at crates\\main\\git\\core\\src\\lib.rs:12:5\n    at /home/dev/x/lib.rs:3:1";
        let frames = frames_of_text(stack).unwrap().frames;
        assert_eq!(frames.len(), 2);
        let [outer, inner] = &frames[..] else { return };
        assert_eq!(
            inner.filename.as_deref(),
            Some("crates/main/git/core/src/lib.rs")
        );
        assert_eq!(
            (inner.lineno, inner.colno, inner.in_app),
            (Some(12), Some(5), Some(true))
        );
        assert_eq!(outer.filename.as_deref(), Some("lib.rs"));
        assert_eq!(outer.in_app, Some(false));
        assert_eq!(frames_of_text("no stack at all"), None);
    }

    #[test]
    fn a_long_stack_keeps_its_innermost_frames() {
        let lines = (0..70).map(|line| format!("\n    at crates/a.rs:{line}:1"));
        let stack = format!("Error{}", lines.collect::<String>());
        let frames = frames_of_text(&stack).unwrap().frames;
        let ends = [frames.first(), frames.last()].map(|frame| frame.unwrap().lineno);
        assert_eq!((frames.len(), ends), (50, [Some(49), Some(0)]));
    }

    #[test]
    fn a_file_of_the_user_is_not_named() {
        let stack = "Error\n    at go (/home/dev/title/title.js:4:9)\n    at file:///C:/title.js:1:2\n    at map (<anonymous>)";
        let frames = frames_of_text(stack).unwrap().frames;
        assert_eq!(frames.len(), 3);
        for frame in frames {
            assert_eq!(frame.filename.as_deref(), Some("elsewhere"));
        }
    }

    #[test]
    fn webkit_has_a_way_of_its_own_to_write_a_stack() {
        let stack = "<?>.wasm-function[7]@[wasm code]\ngo@http://127.0.0.1:81/app.js:4:9\n@app.js:1:2\nmail me@home:1:2";
        let frames = frames_of_text(stack).unwrap().frames;
        assert_eq!(frames.len(), 3);
        let [first, script, page] = &frames[..] else {
            return;
        };
        assert_eq!(page.function.as_deref(), Some("wasm-function[7]"));
        assert_eq!((page.in_app, &page.filename), (Some(true), &None));
        assert_eq!(script.function.as_deref(), Some("go"));
        assert_eq!(
            (script.filename.as_deref(), script.lineno),
            (Some("app.js"), Some(4))
        );
        assert_eq!(first.function, None);
    }

    #[test]
    fn a_frame_of_the_page_has_its_address_in_the_file() {
        let stack = "Error\n    at draw[1f] (http://127.0.0.1:81/app_bg.wasm?key=k:wasm-function[7]:0x1f2)\n    at http://127.0.0.1:81/app.js:4:9";
        let frames = frames_of_text(stack).unwrap().frames;
        assert_eq!(frames.len(), 2);
        let [script, page] = &frames[..] else { return };
        assert_eq!(page.function.as_deref(), Some("draw[1f]"));
        assert_eq!(page.package.as_deref(), Some("app_bg.wasm"));
        assert_eq!(page.instruction_addr, Some(Addr(0x1f2)));
        assert_eq!(
            (script.filename.as_deref(), script.lineno),
            (Some("app.js"), Some(4))
        );
    }
}
