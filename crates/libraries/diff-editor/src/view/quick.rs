//! The box over a text in which a line to go to is typed, or one of a list is chosen. What it shows, and what the text
//! does meanwhile. Parts of `quickAccess.js`, `editorNavigationQuickAccess.js`, `gotoLineQuickAccess.js`,
//! `helpQuickAccess.js`, `quickInput.js` and `quickInputList.js`. Monaco translates none of its texts here.
//!
//! Left out: the list of all commands, which is empty here, and the names in a file, which come from the language workers.

use std::fmt::Write as _;

use super::copied::System;
use super::goto::asked;
use super::matching::{Piece, compare, matches};
use super::text::Text;
use crate::ranges::Position;

/// How high a row of the list is.
pub const ROW: i64 = 22;
/// The free room below the rows, inside the highest that a list can be.
pub const BELOW_ROWS: i64 = 7;
const WIDEST: f64 = 600.0;
/// The part of a text's width that the box takes when that is less.
const PART_OF_WIDTH: f64 = 0.62;

/// What the box asks for, by the sign that its text starts with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Topic {
    /// Which of the others there are.
    #[default]
    Help,
    Line,
    Offset,
    /// A name in the file.
    Name,
    Command,
    /// One of a list that something else made.
    Choice,
}

impl Topic {
    fn of(typed: &str) -> Self {
        match typed.as_bytes() {
            [b':', b':', ..] => Self::Offset,
            [b':', ..] => Self::Line,
            [b'@', ..] => Self::Name,
            [b'>', ..] => Self::Command,
            _ => Self::Help,
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Line => ":",
            Self::Offset => "::",
            Self::Name => "@",
            Self::Command => ">",
            Self::Help | Self::Choice => "",
        }
    }

    /// Whether it leads to a place in the text, which goes back to where it was when nothing is chosen.
    fn leads(self) -> bool {
        matches!(self, Self::Line | Self::Offset | Self::Name)
    }
}

/// One of the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Item {
    label: String,
    description: &'static str,
    /// What is said of it to a screen reader, when that is not its label.
    told: Option<String>,
    /// The key that does the same, on a Mac and elsewhere.
    keys: Option<[(&'static str, &'static [&'static str]); 2]>,
    goes_to: Option<Position>,
    opens: &'static str,
}

/// One that is shown, with what is bold in it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    item: usize,
    bold: Vec<Piece>,
}

/// Something the text or the page has to do. They come in the order of the original.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// Keep where the text is scrolled to and what is selected, by a number.
    Keep(u32),
    GoBack(u32),
    /// Scroll a place to the middle.
    Show(Position),
    /// Mark its line. The two topics that do so have a mark each.
    Mark(Topic, Position),
    Unmark(Topic),
    Select(Position),
    FocusText,
    /// Give the focus back to what had it.
    ReturnFocus,
    Tell(String),
}

/// Which of the list to go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    First,
    Last,
    Next,
    Previous,
    NextPage,
    PreviousPage,
    /// The groups a list can have. There are none here, so it is one group.
    NextGroup,
    PreviousGroup,
}

/// How the box is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    ByKey,
    /// The focus went elsewhere.
    ByFocus {
        /// To the text or to something over it. Else the text does not go back, because the original asks for that of
        /// the text that has the focus.
        in_text: bool,
    },
}

/// The box of one text. It stays when it is closed, and is used again.
#[derive(Clone, Debug, Default)]
pub struct QuickBox {
    is_open: bool,
    topic: Topic,
    title: Option<&'static str>,
    value: String,
    /// What is to be selected in the field, in units.
    selection: Option<(usize, usize)>,
    items: Vec<Item>,
    rows: Vec<Row>,
    focused: Option<usize>,
    /// How far the list is scrolled, and how much of it is seen.
    top: i64,
    room: i64,
    counts_from_zero: bool,
    /// Something was chosen since it asks for this topic.
    has_chosen: bool,
    /// What was chosen last of the list as it is.
    chosen: Option<usize>,
    /// The number of what was kept last.
    kept: u32,
    marked: [bool; 2],
    tasks: Vec<Task>,
}

/// The keys of a row on a Mac and on the others, each as it is told and as it is drawn.
type HelpKeys = Option<[(&'static str, &'static [&'static str]); 2]>;

const HELP: [(&str, &str, &str, HelpKeys); 6] = [
    ("\u{2026}", "", "Show all Quick Access Providers", None),
    (
        ":",
        ":",
        "Go to Line/Column...",
        Some([
            ("Control+G", &["\u{2303}", "G"]),
            ("Control+G", &["Ctrl", "G"]),
        ]),
    ),
    ("::", "::", "Go to Offset...", None),
    (
        "@",
        "@",
        "Go to Symbol...",
        Some([
            ("Shift+Command+O", &["\u{21E7}", "\u{2318}", "O"]),
            ("Control+Shift+O", &["Ctrl", "Shift", "O"]),
        ]),
    ),
    ("@:", "@:", "Go to Symbol by Category...", None),
    (
        ">",
        ">",
        "Show And Run Commands",
        Some([("F1", &["F1"]), ("F1", &["F1"])]),
    ),
];

const NO_NAMES: &str = "The active text editor does not provide symbol information.";
const LINE_LABEL: &str =
    "Go to line. Type a line number, optionally followed by colon and column number.";
const USUAL_LABEL: &str = "Type to narrow down results.";
const FROM_ZERO: &str = "Toggle Zero-Based Offset";

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

impl QuickBox {
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// What is to be selected in the field, once.
    pub fn take_selection(&mut self) -> Option<(usize, usize)> {
        self.selection.take()
    }

    pub fn take_tasks(&mut self) -> Vec<Task> {
        std::mem::take(&mut self.tasks)
    }

    /// How characters are counted. All texts of a page share it.
    #[must_use]
    pub fn counts_from_zero(&self) -> bool {
        self.counts_from_zero
    }

    pub fn count_from_zero(&mut self, counts_from_zero: bool) {
        self.counts_from_zero = counts_from_zero;
    }

    /// The button that changes that, and whether it is on.
    #[must_use]
    pub fn button(&self) -> Option<bool> {
        (self.topic == Topic::Offset).then_some(self.counts_from_zero)
    }

    /// Presses the button.
    pub fn switch_start(&mut self, text: &Text) {
        self.counts_from_zero = !self.counts_from_zero;
        self.update(text);
    }

    // Opening and typing

    /// Asks for a line. What was typed for something else stays.
    pub fn ask_for_line(&mut self, text: &Text) {
        self.show(Topic::Line.prefix(), false, text);
    }

    /// Lets one of a list be chosen.
    pub fn ask_for_choice(&mut self, title: &'static str, labels: Vec<String>) {
        let old = self.is_open.then(|| self.clone());
        self.begin(Topic::Choice, String::new());
        self.title = Some(title);
        self.selection = Some((0, 0));
        let labels = labels.into_iter();
        self.items = labels
            .map(|label| Item {
                label,
                ..Item::default()
            })
            .collect();
        self.filter();
        self.end(old, true);
    }

    fn show(&mut self, typed: &str, keeps_typed: bool, text: &Text) {
        let topic = Topic::of(typed);
        let was_open = self.is_open && self.topic != Topic::Choice;
        let prefix = topic.prefix();
        if was_open && self.topic == topic {
            let end = units(&self.value);
            self.selection = Some((if keeps_typed { end } else { prefix.len() }, end));
            return;
        }
        let mut value = typed.to_owned();
        if was_open && !keeps_typed {
            let rest = self
                .value
                .strip_prefix(self.topic.prefix())
                .unwrap_or_default();
            if !rest.is_empty() {
                value = format!("{prefix}{rest}");
            }
        }
        let is_same = was_open && self.value == value;
        let old = self.is_open.then(|| self.clone());
        self.begin(topic, value);
        if !is_same {
            let end = units(&self.value);
            self.selection = Some((if keeps_typed { end } else { prefix.len() }, end));
        }
        self.update(text);
        self.end(old, true);
    }

    fn begin(&mut self, topic: Topic, value: String) {
        self.is_open = true;
        self.topic = topic;
        self.title = None;
        self.value = value;
        self.has_chosen = false;
        if topic.leads() {
            self.keep();
        }
    }

    /// Hears that the cursor of the text is elsewhere, which is then where the text goes back to.
    pub fn see_cursor(&mut self) {
        if self.is_open && self.topic.leads() {
            self.keep();
        }
    }

    fn keep(&mut self) {
        self.kept += 1;
        self.tasks.push(Task::Keep(self.kept));
    }

    /// Ends what the box asked for before. The text goes back only after the new one shows its place, which the reader
    /// then does not see. Kept.
    fn end(&mut self, old: Option<Self>, goes_back: bool) {
        let Some(old) = old else {
            return;
        };
        if goes_back && old.topic.leads() && !old.has_chosen {
            self.tasks.push(Task::GoBack(old.kept));
        }
        self.unmark(old.topic);
    }

    fn mark_of(topic: Topic) -> usize {
        usize::from(topic == Topic::Offset)
    }

    fn unmark(&mut self, topic: Topic) {
        let has_mark = matches!(topic, Topic::Line | Topic::Offset);
        if has_mark && std::mem::take(&mut self.marked[Self::mark_of(topic)]) {
            self.tasks.push(Task::Unmark(topic));
        }
    }

    /// Hears that the field has another text.
    pub fn see_typed(&mut self, typed: &str, text: &Text) {
        if !self.is_open || self.value == typed {
            return;
        }
        if self.topic == Topic::Choice {
            typed.clone_into(&mut self.value);
            return self.filter();
        }
        if Topic::of(typed) != self.topic {
            let selection = self.selection;
            self.show(typed, true, text);
            // The cursor in the field stays.
            self.selection = selection;
            return;
        }
        typed.clone_into(&mut self.value);
        if self.topic == Topic::Help {
            // The list takes its first sign for the one that asks for help, which this editor does not have. Of a sign
            // of two units it takes the first one, and what is left then asks for nothing. Kept.
            let first = typed.chars().next().filter(|first| first.len_utf16() == 1);
            let rest = first.map_or("", |first| &typed[first.len_utf8()..]);
            let other = Topic::of(rest);
            if other != Topic::Help {
                return self.show(other.prefix(), true, text);
            }
        }
        self.update(text);
    }

    // The list

    /// Makes the list again for what is typed.
    fn update(&mut self, text: &Text) {
        let labeled = |label: &str| Item {
            label: label.to_owned(),
            ..Item::default()
        };
        match self.topic {
            Topic::Line | Topic::Offset => self.look_for_place(text),
            Topic::Name => self.items = vec![labeled(NO_NAMES)],
            Topic::Command => self.items = Vec::new(),
            Topic::Help => {
                let all = HELP.into_iter();
                self.items = all
                    .map(|(label, opens, description, keys)| Item {
                        description,
                        told: Some(format!("{label}, {description}")),
                        keys,
                        opens,
                        ..labeled(label)
                    })
                    .collect();
            }
            Topic::Choice => {}
        }
        self.chosen = None;
        self.filter();
    }

    fn look_for_place(&mut self, text: &Text) {
        let typed = self.value.trim_matches(super::characters::is_space_letter);
        let typed = typed.strip_prefix(':').unwrap_or(typed);
        let asked = asked(text, typed, self.counts_from_zero);
        let told = asked.place.map(|Position { line, column }| {
            format!("Go to line {line}, column {column}. Press Enter to navigate.")
        });
        self.items = vec![Item {
            label: asked.label,
            told,
            goes_to: asked.place,
            ..Item::default()
        }];
        match asked.place {
            Some(place) => {
                self.marked[Self::mark_of(self.topic)] = true;
                self.tasks.push(Task::Show(place));
                self.tasks.push(Task::Mark(self.topic, place));
            }
            None => self.unmark(self.topic),
        }
    }

    /// Shows those of the list that fit what is typed, the best first.
    fn filter(&mut self) {
        let is_filtered = matches!(self.topic, Topic::Help | Topic::Choice);
        let query = self.value.trim_matches(super::characters::is_space_letter);
        let items = self.items.iter().enumerate();
        if is_filtered && !query.is_empty() {
            let found = items.filter_map(|(item, own)| {
                let bold = matches(query, &own.label)?;
                Some(Row { item, bold })
            });
            self.rows = found.collect();
            // It compares with all that is typed, blanks included. Kept.
            let typed = self.value.to_lowercase();
            let label = |row: &Row| self.items[row.item].label.as_str();
            self.rows
                .sort_by(|one, other| compare(label(one), label(other), &typed));
        } else {
            let all = items.map(|(item, _)| Row {
                item,
                bold: Vec::new(),
            });
            self.rows = all.collect();
        }
        self.focused = (!self.rows.is_empty()).then_some(0);
        self.top = 0;
    }

    /// How high all rows are.
    #[must_use]
    pub fn rows_height(&self) -> i64 {
        i64::try_from(self.rows.len()).unwrap_or(0) * ROW
    }

    /// Hears how much of the rows is seen.
    pub fn set_room(&mut self, room: i64) {
        self.room = room;
        self.scroll_to(self.top);
    }

    #[must_use]
    pub fn room(&self) -> i64 {
        self.room
    }

    #[must_use]
    pub fn top(&self) -> i64 {
        self.top
    }

    pub fn scroll_to(&mut self, top: i64) {
        self.top = top.clamp(0, (self.rows_height() - self.room).max(0));
    }

    /// The row at a height of the list. Past the last it is their count.
    fn row_at(&self, height: i64) -> usize {
        let row = usize::try_from(height / ROW).unwrap_or(0);
        row.min(self.rows.len())
    }

    fn top_of(row: usize) -> i64 {
        i64::try_from(row).unwrap_or(0) * ROW
    }

    /// Goes to a row, and scrolls it into view: `reveal` of the list.
    fn go_to(&mut self, row: usize) {
        self.focused = Some(row);
        let (top, bottom) = (Self::top_of(row), Self::top_of(row + 1));
        let (is_above, is_below) = (top < self.top, bottom >= self.top + self.room);
        if is_above && is_below {
            return;
        }
        if is_above || (is_below && ROW >= self.room) {
            self.scroll_to(top);
        } else if is_below {
            self.scroll_to(bottom - self.room);
        }
    }

    /// Goes to another row. From the last one the first is next.
    pub fn go(&mut self, step: Step) {
        let count = self.rows.len();
        let Some(last) = count.checked_sub(1) else {
            return;
        };
        match step {
            Step::First => {
                self.top = 0;
                self.go_to(0);
            }
            Step::PreviousGroup => self.go_to(0),
            Step::NextGroup if self.focused != Some(0) => self.go_to(0),
            Step::Last | Step::NextGroup => {
                self.scroll_to(self.rows_height());
                self.go_to(last);
            }
            Step::Next => self.go_to(self.focused.map_or(0, |row| (row + 1) % count)),
            Step::Previous => self.go_to(self.focused.map_or(last, |row| (row + last) % count)),
            Step::NextPage => self.go_page_down(),
            Step::PreviousPage => self.go_page_up(),
        }
    }

    fn go_page_down(&mut self) {
        let last_seen = |own: &Self| own.row_at(own.top + own.room).saturating_sub(1);
        let row = last_seen(self);
        if self.focused.is_none_or(|focused| focused < row) {
            return self.go_to(row);
        }
        let before = self.top;
        self.scroll_to(self.top + self.room);
        if self.top != before {
            self.go_to(last_seen(self));
        }
    }

    fn go_page_up(&mut self) {
        let first_seen = |own: &Self| match own.top {
            0 => 0,
            top => (own.row_at(top - 1) + 1).min(own.rows.len()),
        };
        let row = first_seen(self);
        if self.focused.is_none_or(|focused| focused > row) {
            return self.go_to(row);
        }
        let before = self.top;
        self.scroll_to(self.top - self.room);
        if self.top != before {
            self.go_to(first_seen(self));
        }
    }

    // Choosing and closing

    /// Takes the one of the list that is gone to. `stays` leaves the box open.
    pub fn accept(&mut self, stays: bool, text: &Text) {
        if !self.is_open || (stays && !self.topic.leads()) {
            return;
        }
        let row = self.focused.and_then(|row| self.rows.get(row));
        if let Some(item) = row.map(|row| row.item) {
            self.choose(item, stays, text);
        }
    }

    /// Hears a press on a row. One that was chosen already is not chosen again. Kept.
    pub fn press(&mut self, row: usize, stays: bool, text: &Text) {
        let Some(item) = self
            .rows
            .get(row)
            .map(|row| row.item)
            .filter(|_| self.is_open)
        else {
            return;
        };
        self.focused = Some(row);
        if self.chosen != Some(item) {
            self.choose(item, stays, text);
        }
    }

    fn choose(&mut self, item: usize, stays: bool, text: &Text) {
        (self.has_chosen, self.chosen) = (true, Some(item));
        let Some(Item { goes_to, opens, .. }) = self.items.get(item) else {
            return;
        };
        let (goes_to, opens) = (*goes_to, *opens);
        match self.topic {
            Topic::Line | Topic::Offset => {
                let Some(place) = goes_to else {
                    return;
                };
                self.tasks.push(Task::Select(place));
                self.keep();
                self.tasks.push(Task::Show(place));
                if !stays {
                    self.tasks.push(Task::FocusText);
                }
                let Position { line, column } = place;
                let own = String::from_utf16_lossy(text.line(line));
                self.tasks
                    .push(Task::Tell(format!("Line {line}, column {column}: {own}")));
                if !stays {
                    self.shut(true);
                }
            }
            Topic::Help => self.show(opens, true, text),
            // What is chosen changes a setting that no editor reads. Kept.
            Topic::Choice => self.close(Closing::ByKey),
            Topic::Name | Topic::Command => {}
        }
    }

    pub fn close(&mut self, closing: Closing) {
        if !self.is_open {
            return;
        }
        if closing == Closing::ByKey {
            self.tasks.push(Task::ReturnFocus);
        }
        self.shut(closing != Closing::ByFocus { in_text: false });
    }

    fn shut(&mut self, goes_back: bool) {
        self.is_open = false;
        self.end(Some(self.clone()), goes_back);
    }

    /// Goes away with its text, which needs nothing any more.
    pub fn forget(&mut self) {
        *self = Self {
            counts_from_zero: self.counts_from_zero,
            ..Self::default()
        };
    }

    // How it looks

    #[must_use]
    pub fn topic(&self) -> Topic {
        self.topic
    }

    #[must_use]
    pub fn title(&self) -> Option<&'static str> {
        self.title
    }

    /// What the field and the list are called.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self.topic {
            Topic::Line | Topic::Offset => LINE_LABEL,
            Topic::Name => NO_NAMES,
            Topic::Help | Topic::Command => USUAL_LABEL,
            Topic::Choice => self.title.unwrap_or(USUAL_LABEL),
        }
    }

    /// All that is in the box.
    #[must_use]
    pub fn markup(&self, frame: Frame, system: System) -> String {
        let title = self.title.map_or(String::new(), |title| {
            format!(
                "<div class=\"quick-input-titlebar\" \
                 style=\"background-color: var(--vscode-quickInputTitle-background);\">\
                 <div class=\"quick-input-title\">{title}</div></div>"
            )
        });
        let bar = if self.topic == Topic::Choice {
            String::new()
        } else {
            format!(
                "<div class=\"monaco-action-bar\">{}</div>",
                self.buttons_markup()
            )
        };
        let mac = if system == System::Mac { " mac" } else { "" };
        let label = self.label();
        let empty = if self.value.is_empty() { " empty" } else { "" };
        let focused = if self.focused.is_some() {
            " element-focused"
        } else {
            ""
        };
        let (of_field, of_list, popup) = if self.named().is_some() {
            (
                "aria-activedescendant=\"list_id_0\" aria-autocomplete=\"list\" ",
                "aria-activedescendant=\"list_id_0\" ",
                "aria-haspopup=\"listbox\" ",
            )
        } else {
            ("", "", "")
        };
        format!(
            "{title}<div class=\"quick-input-header\"><div class=\"quick-input-and-message\">\
             <div class=\"quick-input-filter\"><div class=\"quick-input-box\"><div class=\"monaco-findInput\">\
             <div class=\"monaco-inputbox idle synthetic-focus\" \
             style=\"background-color: var(--vscode-input-background); color: var(--vscode-input-foreground); \
             border: 1px solid var(--vscode-input-border, transparent);\"><div class=\"ibwrapper\">\
             <input {of_field}aria-controls=\"quickInput_list\" aria-describedby=\"quickInput_message\" \
             {popup}aria-label=\"{label}\" autocapitalize=\"off\" autocorrect=\"off\" class=\"input{empty}\" \
             placeholder=\"\" spellcheck=\"false\" \
             style=\"background-color: inherit; color: var(--vscode-input-foreground); width: calc(100% - 0px);\" \
             type=\"text\" wrap=\"off\"></div>{bar}</div></div></div>\
             <div aria-atomic=\"true\" aria-live=\"polite\" class=\"quick-input-visible-count\">\
             <div class=\"monaco-count-badge\" style=\"background-color: var(--vscode-badge-background); \
             color: var(--vscode-badge-foreground); border: 1px solid var(--vscode-contrastBorder);\">{}</div>\
             </div></div></div></div>\
             <div aria-hidden=\"true\" aria-label=\"Progress\" aria-valuemin=\"0\" \
             class=\"monaco-progress-container quick-input-progress done\" role=\"progressbar\">\
             <div class=\"progress-bit\" style=\"background-color: var(--vscode-progressBar-background); \
             width: inherit; opacity: 1;\"></div></div>\
             <div class=\"quick-input-list\"><div {of_list}aria-label=\"{label}\" \
             class=\"monaco-list list_id mouse-support selection-none{focused}\" id=\"quickInput_list\" \
             role=\"listbox\" style=\"max-height: {}px;\" tabindex=\"0\">\
             <div class=\"monaco-scrollable-element {mac}\" role=\"presentation\" \
             style=\"position: relative; overflow: hidden;\">\
             <div class=\"monaco-list-rows\" style=\"transform: translate3d(0px, 0px, 0px); overflow: hidden; \
             contain: strict; height: {}px; left: -0px; top: -{}px;\">{}</div></div></div></div>",
            self.count_text(),
            frame.list_height,
            self.rows_height(),
            self.top,
            self.rows_markup(system),
        )
    }

    /// How many rows there are, for a screen reader.
    #[must_use]
    pub fn count_text(&self) -> String {
        format!("{} Results", self.rows.len())
    }

    #[must_use]
    pub fn focused(&self) -> Option<usize> {
        self.focused
    }

    /// The focused row, for a screen reader. A list too low for any row names none.
    #[must_use]
    pub fn named(&self) -> Option<usize> {
        self.focused.filter(|_| self.room > 0)
    }

    /// The buttons in the field.
    #[must_use]
    pub fn buttons_markup(&self) -> String {
        let Some(is_on) = self.button() else {
            return "<ul class=\"actions-container\" role=\"presentation\"></ul>".to_owned();
        };
        let (checked, style) = if is_on {
            (
                " checked",
                "color: var(--vscode-inputOption-activeForeground); --monaco-custom-toggle-border-color: \
                 var(--vscode-inputOption-activeBorder); background-color: \
                 var(--vscode-inputOption-activeBackground);",
            )
        } else {
            ("", "color: inherit;")
        };
        format!(
            "<ul class=\"actions-container\" role=\"toolbar\"><li class=\"action-item\" role=\"presentation\">\
             <div aria-checked=\"{is_on}\" aria-disabled=\"false\" aria-label=\"{FROM_ZERO}\" \
             class=\"monaco-custom-toggle codicon codicon-index-zero{checked}\" role=\"checkbox\" \
             style=\"{style}\" tabindex=\"0\"></div></li></ul>"
        )
    }

    /// The rows that are seen.
    #[must_use]
    pub fn rows_markup(&self, system: System) -> String {
        let mut markup = String::new();
        if self.room > 0 && !self.rows.is_empty() {
            let last = self.row_at(self.top + self.room - 1) + 1;
            for row in self.row_at(self.top)..last.min(self.rows.len()) {
                self.write_row(&mut markup, row, system);
            }
        }
        markup
    }

    fn write_row(&self, markup: &mut String, index: usize, system: System) {
        let (Some(row), count) = (self.rows.get(index), self.rows.len()) else {
            return;
        };
        let Some(item) = self.items.get(row.item) else {
            return;
        };
        let told = item.told.as_ref().unwrap_or(&item.label);
        let told = told.replace('&', "&amp;").replace('"', "&quot;");
        let focused = if self.focused == Some(index) {
            " focused"
        } else {
            ""
        };
        let parity = if index.is_multiple_of(2) {
            "even"
        } else {
            "odd"
        };
        let description = if item.description.is_empty() {
            String::new()
        } else {
            format!(
                "<span class=\"monaco-icon-description-container\"><span class=\"label-description\">\
                 <span class=\"monaco-highlighted-label\">{}</span></span></span>",
                escaped(item.description)
            )
        };
        // Writing to a text cannot fail.
        let _ = write!(
            markup,
            "<div aria-label=\"{told}\" aria-level=\"1\" aria-posinset=\"{}\" aria-setsize=\"{count}\" \
             class=\"monaco-list-row{focused}\" data-index=\"{index}\" data-last-element=\"{}\" \
             data-parity=\"{parity}\" draggable=\"false\" id=\"list_id_{index}\" role=\"option\" \
             style=\"top: {}px; height: {ROW}px;\"><div class=\"monaco-tl-row\"><div class=\"monaco-tl-contents\">\
             <div class=\"quick-input-list-entry\"><label class=\"quick-input-list-label\">\
             <div class=\"quick-input-list-rows\"><div class=\"quick-input-list-row\">\
             <div aria-label=\"\" class=\"monaco-icon-label\"><div></div><div class=\"monaco-icon-label-container\">\
             <span class=\"monaco-icon-name-container\"><a class=\"label-name\">\
             <span class=\"monaco-highlighted-label\">{}</span></a></span>{description}</div></div>\
             <div class=\"quick-input-list-entry-keybinding\">{}</div></div>\
             <div class=\"quick-input-list-row\"><div class=\"quick-input-list-label-meta\"></div></div></div>\
             </label></div></div></div></div>",
            index + 1,
            index + 1 == count,
            Self::top_of(index),
            with_bold(&item.label, &row.bold),
            keys_markup(item, system),
        );
    }
}

fn keys_markup(item: &Item, system: System) -> String {
    let Some([on_mac, elsewhere]) = item.keys else {
        return "<div class=\"monaco-keybinding\"></div>".to_owned();
    };
    let ((told, keys), between) = if system == System::Mac {
        (on_mac, "")
    } else {
        (
            elsewhere,
            "<span class=\"monaco-keybinding-key-separator\">+</span>",
        )
    };
    let keys: Vec<String> = keys
        .iter()
        .map(|key| format!("<span class=\"monaco-keybinding-key\">{key}</span>"))
        .collect();
    format!(
        "<div aria-label=\"{told}\" class=\"monaco-keybinding\">{}</div>",
        keys.join(between)
    )
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn with_bold(label: &str, bold: &[Piece]) -> String {
    let units: Vec<u16> = label.encode_utf16().collect();
    let part = |from: usize, to: usize| {
        let part = units.get(from..to.min(units.len()));
        escaped(&String::from_utf16_lossy(part.unwrap_or_default()))
    };
    let mut markup = String::new();
    let mut end = 0;
    for piece in bold {
        markup.push_str(&part(end, piece.start));
        let _ = write!(
            markup,
            "<span class=\"highlight\">{}</span>",
            part(piece.start, piece.end)
        );
        end = piece.end;
    }
    markup.push_str(&part(end, units.len()));
    markup
}

/// Where the box stands over a text, and how high its list can be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub left: f64,
    pub width: f64,
    pub list_height: i64,
}

impl Frame {
    /// `updateLayout`, for a text this large.
    #[must_use]
    pub fn over(width: i64, height: i64) -> Self {
        let full = super::scroll::float(width);
        let width = (full * PART_OF_WIDTH).min(WIDEST);
        // It ends in the middle of a row, so that more rows show.
        let two_rows = 2 * ROW;
        Self {
            left: (full / 2.0 - width / 2.0).round(),
            width,
            list_height: height * 2 / 5 / two_rows * two_rows + 6,
        }
    }
}
