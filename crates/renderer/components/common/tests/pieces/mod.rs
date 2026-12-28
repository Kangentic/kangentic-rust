//! Markup taken apart, so what Dioxus writes can stand beside what React writes.

const CLOSED_BY_THEMSELVES: [&str; 11] = [
    "path", "rect", "circle", "line", "polyline", "polygon", "ellipse", "input", "img", "br", "col",
];

fn plain(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&#60;", "<")
        .replace("&gt;", ">")
        .replace("&#62;", ">")
        .replace("&#38;", "&")
        .replace("&amp;", "&")
}

/// The attributes of a tag, sorted. Dioxus writes `disabled=true` where React writes `disabled=""`.
fn attributes(mut rest: &str) -> Vec<String> {
    let mut found = Vec::new();
    while let Some((name, after)) = rest.split_once('=') {
        let name = name.trim();
        if let Some(quoted) = after.strip_prefix('"') {
            let (value, after) = quoted.split_once('"').expect("a closed value");
            let value = if name == "class" {
                plain(value)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            } else if name == "style" {
                // Dioxus ends each property with one, and React only parts them.
                plain(value.trim_end_matches(';'))
            } else {
                plain(value)
            };
            found.push(format!("{name}={value}"));
            rest = after;
        } else {
            let end = after.find([' ', '/']).unwrap_or(after.len());
            if &after[..end] != "false" {
                found.push(format!("{name}="));
            }
            rest = &after[end..];
        }
    }
    found.sort_unstable();
    found
}

/// The markup as a list of tags and texts, as `pieces` in `record.ts` does it.
pub fn pieces(html: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut ends_in_text = false;
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.split_once("-->").expect("a closed comment").1;
            continue;
        }
        if let Some(tag) = rest.strip_prefix('<') {
            let (tag, after) = tag.split_once('>').expect("a closed tag");
            rest = after;
            let end = tag.find([' ', '>']).unwrap_or(tag.len());
            let (name, more) = tag.split_at(end);
            let name = name.trim_end_matches(|letter| letter == '/' && name.len() > 1);
            if name
                .strip_prefix('/')
                .is_some_and(|name| CLOSED_BY_THEMSELVES.contains(&name))
            {
                continue;
            }
            let mut piece = vec![format!("<{name}")];
            piece.extend(attributes(more));
            found.push(piece.join(" | "));
            ends_in_text = false;
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let text = plain(&rest[..end]);
            match found.last_mut().filter(|_| ends_in_text) {
                Some(last) => last.push_str(&text),
                None => found.push(text),
            }
            ends_in_text = true;
            rest = &rest[end..];
        }
    }
    found
}
