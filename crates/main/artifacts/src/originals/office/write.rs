//! The blocks as a page, and as Markdown.

use std::iter::repeat_n;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_shared_domain::js::{trim, trim_end, trim_start};

use super::{OfficeBlock, OfficeFormat, Run, Unit, safe_href};
use crate::js::{encode_uri, grouped};

fn html_text(text: &str) -> String {
    escape_html(text).replace('\n', "<br>")
}

fn html_runs(runs: &[Run]) -> String {
    let runs = runs.iter().map(|run| {
        let mut html = html_text(&run.text);
        if run.bold {
            html = format!("<strong>{html}</strong>");
        }
        if run.italic {
            html = format!("<em>{html}</em>");
        }
        match run.href.as_deref().and_then(safe_href) {
            Some(href) => format!("<a href=\"{}\">{html}</a>", escape_html(href)),
            None => html,
        }
    });
    runs.collect()
}

fn html_table(rows: &[Vec<String>], header_row: bool) -> String {
    let rows = rows.iter().enumerate().map(|(index, row)| {
        let tag = if header_row && index == 0 { "th" } else { "td" };
        let cells = row
            .iter()
            .map(|text| format!("<{tag}>{}</{tag}>", html_text(text)));
        format!("<tr>{}</tr>", cells.collect::<String>())
    });
    format!("<table>\n{}\n</table>", rows.collect::<Vec<_>>().join("\n"))
}

/// The lists open around an item, outermost first, by whether each has numbers.
#[derive(Default)]
struct OpenLists(Vec<bool>);

impl OpenLists {
    fn open(&mut self, ordered: bool, html: &mut Vec<String>) {
        self.0.push(ordered);
        html.push(if ordered { "<ol>" } else { "<ul>" }.to_owned());
    }

    fn close(&mut self, html: &mut Vec<String>) {
        if let Some(ordered) = self.0.pop() {
            html.push(if ordered { "</ol>" } else { "</ul>" }.to_owned());
        }
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "a list is at most nine deep, or as deep as its caller asks"
    )]
    fn depth(&self) -> f64 {
        self.0.len() as f64
    }

    fn close_to(&mut self, depth: f64, html: &mut Vec<String>) {
        while self.depth() > depth {
            self.close(html);
        }
    }
}

/// `officeHtml(blocks, format)`: the body of the page.
#[must_use]
pub fn office_html(blocks: &[OfficeBlock], format: OfficeFormat) -> String {
    let mut html: Vec<String> = Vec::new();
    let mut lists = OpenLists::default();
    for block in blocks {
        if !matches!(block, OfficeBlock::Paragraph { list: Some(_), .. }) {
            lists.close_to(0.0, &mut html);
        }
        match block {
            OfficeBlock::Heading { level, runs } => {
                let level = level.clamp(&1, &6);
                html.push(format!("<h{level}>{}</h{level}>", html_runs(runs)));
            }
            OfficeBlock::Paragraph { runs, list: None } => {
                html.push(format!("<p>{}</p>", html_runs(runs)));
            }
            OfficeBlock::Paragraph {
                runs,
                list: Some(list),
            } => {
                let depth = list.level.get() + 1.0;
                lists.close_to(depth, &mut html);
                while lists.depth() < depth {
                    lists.open(list.ordered, &mut html);
                }
                if lists
                    .0
                    .last()
                    .is_some_and(|ordered| *ordered != list.ordered)
                {
                    lists.close(&mut html);
                    lists.open(list.ordered, &mut html);
                }
                html.push(format!("<li>{}</li>", html_runs(runs)));
            }
            OfficeBlock::Table {
                rows,
                header_row,
                cut_at,
            } => {
                let table = html_table(rows, *header_row);
                html.push(format!("<div class=\"sheet-wrap\">{table}</div>"));
                if let Some(cut_at) = cut_at {
                    let shown = grouped(*cut_at);
                    html.push(format!("<div class=\"more\">1 - {shown} \u{2026}</div>"));
                }
            }
            OfficeBlock::Picture { source } => {
                let source = escape_html(&encode_uri(source));
                html.push(format!("<p><img src=\"{source}\" alt=\"\"></p>"));
            }
            OfficeBlock::Notes { text } => {
                html.push(format!(
                    "<aside class=\"notes\">{}</aside>",
                    html_text(text)
                ));
            }
            OfficeBlock::More { shown, total, .. } => {
                let (shown, total) = (grouped(*shown), grouped(*total));
                html.push(format!("<div class=\"more\">1 - {shown} / {total}</div>"));
            }
            OfficeBlock::Rule => html.push("<hr>".to_owned()),
        }
    }
    lists.close_to(0.0, &mut html);
    format!(
        "<article class=\"doc office {}\">{}</article>",
        format.as_str(),
        html.join("\n")
    )
}

fn markdown_runs(runs: &[Run]) -> String {
    let runs = runs.iter().map(|run| {
        let whole = run.text.replace('\n', "  \n");
        let inner = trim(&whole);
        if inner.is_empty() {
            return whole;
        }
        // A mark next to a space is no mark, so the spaces go outside.
        let leading = &whole[..whole.len() - trim_start(&whole).len()];
        let trailing = &whole[trim_end(&whole).len()..];
        let mut text = inner.to_owned();
        if run.bold {
            text = format!("**{text}**");
        }
        if run.italic {
            text = format!("*{text}*");
        }
        if let Some(href) = run.href.as_deref().and_then(safe_href) {
            text = format!("[{text}]({href})");
        }
        format!("{leading}{text}{trailing}")
    });
    runs.collect()
}

fn markdown_row(row: &[String]) -> String {
    let cells = row.iter().map(|text| {
        text.replace('\\', "\\\\")
            .replace('|', "\\|")
            .replace('\n', "<br>")
    });
    format!("| {} |", cells.collect::<Vec<_>>().join(" | "))
}

/// `officeMarkdown(blocks, fileName)`: the copy an agent reads.
#[must_use]
pub fn office_markdown(blocks: &[OfficeBlock], file_name: &str) -> String {
    static LINE_END: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r" *\n", ""));
    static BLANK_LINES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\n{3,}", ""));
    // Two hyphens in a row could end the comment.
    let mut name = String::with_capacity(file_name.len());
    for character in file_name.chars() {
        if character == '-' && name.ends_with('-') {
            name.push(' ');
        }
        name.push(character);
    }
    let mut lines = vec![
        format!(
            "<!-- A readable copy of {name}, made by Kangentic. The file itself is beside it. -->"
        ),
        String::new(),
    ];
    let blank = String::new;
    for block in blocks {
        let in_list = matches!(block, OfficeBlock::Paragraph { list: Some(_), .. });
        if !in_list && lines.last().is_some_and(|line| !line.is_empty()) {
            lines.push(blank());
        }
        match block {
            OfficeBlock::Heading { level, runs } => {
                let marks = "#".repeat(*level.clamp(&1, &6));
                let text = LINE_END.replace_all(&markdown_runs(runs), " ");
                lines.extend([format!("{marks} {text}"), blank()]);
            }
            OfficeBlock::Paragraph { runs, list: None } => {
                lines.extend([markdown_runs(runs), blank()]);
            }
            OfficeBlock::Paragraph {
                runs,
                list: Some(list),
            } => {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "`'  '.repeat(level)` drops the fraction as this does, and a level is never negative"
                )]
                let level = list.level.get() as usize;
                let indent = "  ".repeat(level);
                let marker = if list.ordered { "1." } else { "-" };
                let continuation = format!("\n{indent}{}", " ".repeat(marker.len() + 1));
                let text = markdown_runs(runs).replace('\n', &continuation);
                lines.push(format!("{indent}{marker} {text}"));
            }
            OfficeBlock::Table { rows, cut_at, .. } => {
                let (header, rest) = rows
                    .split_first()
                    .map_or((&[][..], &[][..]), |(header, rest)| {
                        (header.as_slice(), rest)
                    });
                lines.push(markdown_row(header));
                let marks = repeat_n(" --- ", header.len()).collect::<Vec<_>>();
                lines.push(format!("|{}|", marks.join("|")));
                lines.extend(rest.iter().map(|row| markdown_row(row)));
                if let Some(cut_at) = cut_at {
                    let more = format!("(The first {cut_at} rows. The file holds more.)");
                    lines.extend([blank(), more]);
                }
                lines.push(blank());
            }
            OfficeBlock::Picture { source } => {
                lines.extend([format!("![picture]({})", encode_uri(source)), blank()]);
            }
            OfficeBlock::Notes { text } => {
                lines.extend(text.split('\n').map(|line| format!("> {line}")));
                lines.push(blank());
            }
            OfficeBlock::More { unit, shown, total } => {
                let unit = match unit {
                    Unit::Sheets => "sheets",
                    Unit::Slides => "slides",
                };
                let more = format!("(The first {shown} {unit}. The file holds {total}.)");
                lines.extend([more, blank()]);
            }
            OfficeBlock::Rule => lines.extend(["---".to_owned(), blank()]),
        }
    }
    let text = BLANK_LINES.replace_all(&lines.join("\n"), "\n\n");
    format!("{}\n", trim_end(&text))
}
