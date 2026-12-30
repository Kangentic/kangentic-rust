//! The row of a card with its issue, its artifacts and its pull request. Without these the pills can overlap, stand crooked beside each
//! other, or cut a word in the middle of a letter, most of all in a narrow column or in a language with long words.
//!
//! Only a real layout shows it. What is measured has a tolerance, because fonts differ between computers.
use serde::Deserialize;

use crate::app::{WINDOW, fill, launch_seeded};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "the link row shares its width equally, centers what fits and cuts what does not, at every column width",
        shares_the_row,
    ),
    (
        "in Russian, a longer state word falls back to the icon instead of overflowing its pill",
        long_words,
    ),
]);

const ISSUE: &str = "task-card-issues";
const PULL_REQUEST: &str = "task-card-pr-link";

/// All cards of the seed. Each has to be there when they are measured.
const TASKS: [&str; 11] = [
    "task-halves",
    "task-pr-only",
    "task-issue-only",
    "task-issue-long",
    "task-art-pr",
    "task-art-all",
    "task-halves-long",
    "task-untracked",
    "task-art-short",
    "task-art-long",
    "task-issue-empty-title",
];

/// The widths a column can have, and the window for each. Ten columns do not fit in 900 pixels, so with `fill` each has its
/// smallest width there.
const WIDTHS: [(&str, Option<(u32, u32)>); 4] = [
    ("narrow", None),
    ("default", None),
    ("wide", None),
    ("fill", Some((900, 700))),
];

/// Reads the row and each pill of a card at one moment.
const MEASURE: &str = r#"(task) => {
  const card = document.querySelector(`[data-task-id="${task}"]`);
  const edges = (element) => {
    if (!element) return null;
    const { left, right, top, bottom, width } = element.getBoundingClientRect();
    return { left, right, top, bottom, width };
  };
  const overflows = (element) => element.scrollWidth > element.clientWidth + 1;
  const measure = (testId) => {
    const pill = card.querySelector(`[data-testid="${testId}"]`);
    if (!pill) return null;
    const outer = pill.getBoundingClientRect();
    const seen = [...pill.children].map((child) => child.getBoundingClientRect()).filter((box) => box.width > 0);
    const name = pill.querySelector(':scope > span.truncate');
    return {
      edges: edges(pill),
      // From the edges of the pill to what it holds.
      before: seen[0].left - outer.left,
      after: outer.right - seen[seen.length - 1].right,
      padding: parseFloat(getComputedStyle(pill).paddingLeft),
      isCut: name ? overflows(name) : false,
      overflows: overflows(pill),
      // The name of an issue or an artifact, or the number of a pull request.
      text: edges(pill.querySelector(':scope > span')),
      // The state of a pull request, when the pill has room for it.
      word: edges(pill.querySelector(':scope > span.text-\\[11px\\]')),
    };
  };
  // The card measures copies of its pills, which must not make the column scroll sideways.
  let scroller = card.parentElement;
  while (scroller && !/(auto|scroll)/.test(getComputedStyle(scroller).overflowY)) scroller = scroller.parentElement;
  return {
    laneOverflows: scroller ? overflows(scroller) : false,
    row: edges(card.querySelector('[data-testid="task-card-links"]')),
    issue: measure('task-card-issues'),
    artifact: measure('task-card-artifacts'),
    pullRequest: measure('task-card-pr-link'),
  };
}"#;

#[derive(Debug, Deserialize)]
struct Edges {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    width: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pill {
    edges: Edges,
    before: f64,
    after: f64,
    padding: f64,
    is_cut: bool,
    overflows: bool,
    text: Option<Edges>,
    word: Option<Edges>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Card {
    lane_overflows: bool,
    row: Option<Edges>,
    issue: Option<Pill>,
    artifact: Option<Pill>,
    pull_request: Option<Pill>,
}

impl Card {
    #[track_caller]
    fn row(&self) -> &Edges {
        self.row.as_ref().expect("the card has a row of links")
    }

    #[track_caller]
    fn issue(&self) -> &Pill {
        self.issue.as_ref().expect("the card has an issue")
    }

    #[track_caller]
    fn artifact(&self) -> &Pill {
        self.artifact.as_ref().expect("the card has an artifact")
    }

    #[track_caller]
    fn pull_request(&self) -> &Pill {
        self.pull_request
            .as_ref()
            .expect("the card has a pull request")
    }
}

impl Pill {
    #[track_caller]
    fn text(&self) -> &Edges {
        self.text.as_ref().expect("the pill has a text")
    }
}

/// The language is set as the app starts, so each has a page of its own.
#[track_caller]
fn open(locale: &str) -> Page {
    set_timeout(60_000);
    let page = launch_seeded(&fill(
        include_str!("seeds/card_link_row_fit.js"),
        &[("LOCALE", locale)],
    ));
    poll(|| page.evaluate("() => document.documentElement.lang")).to_be(locale);
    expect(&pill(&page, "task-art-all", PULL_REQUEST))
        .timeout(10_000)
        .to_be_visible();
    page
}

fn pill(page: &Page, task: &str, kind: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#))
        .get_by_test_id(kind)
}

#[track_caller]
fn measure(page: &Page, task: &str) -> Card {
    page.read(MEASURE, task)
}

/// What does not fit, on all cards. A pill of a pull request chooses its form a frame or more after its column got another width,
/// so this is empty only then.
#[track_caller]
fn misfits(page: &Page) -> Vec<String> {
    let mut misfits = Vec::new();
    for task in TASKS {
        let card = measure(page, task);
        if card.lane_overflows {
            misfits.push(format!("{task}: the column scrolls sideways"));
        }
        let pills = [
            ("issue", card.issue),
            ("artifact", card.artifact),
            ("pull request", card.pull_request),
        ];
        for (name, pill) in pills {
            if pill.is_some_and(|pill| pill.overflows) {
                misfits.push(format!("{task}: the {name} overflows"));
            }
        }
    }
    misfits
}

/// Gives the columns a width, and waits until every pill fits.
#[track_caller]
fn settle_at(page: &Page, width: &str, window: Option<(u32, u32)>) {
    if let Some((width, height)) = window {
        page.set_viewport_size(width, height);
    }
    page.evaluate_with(
        "(columnWidth) => window.__zustandStores.config.getState().updateConfig({ columnWidth })",
        width,
    );
    poll(|| misfits(page)).to_be(Vec::<String>::new());
}

/// Whether two measures are the same but for less than `tolerance` pixels.
fn is_near(one: f64, other: f64, tolerance: f64) -> bool {
    (one - other).abs() < tolerance
}

/// Two pills have the same width, and reach from one end of the row to the other.
#[track_caller]
fn expect_halves(first: &Pill, second: &Pill, row: &Edges) {
    let (first, second) = (&first.edges, &second.edges);
    assert!(
        is_near(first.width, second.width, 2.0),
        "not equal: {first:?}, {second:?}"
    );
    assert!(
        is_near(second.right - first.left, row.width, 2.0),
        "they do not span the row: {first:?}, {second:?}, {row:?}"
    );
}

#[track_caller]
fn expect_whole_row(pill: &Pill, row: &Edges) {
    assert!(
        is_near(pill.edges.width, row.width, 2.0),
        "it does not span the row: {pill:?}, {row:?}"
    );
}

#[track_caller]
fn expect_centered(pill: &Pill) {
    assert!(
        is_near(pill.before, pill.after, 3.0),
        "it is not in the middle: {pill:?}"
    );
}

/// A name that is too long begins at the left edge, and what is cut off is its end.
#[track_caller]
fn expect_cut_at_the_end(pill: &Pill) {
    assert!(pill.is_cut, "it is not cut: {pill:?}");
    assert!(
        is_near(pill.before, pill.padding, 1.0),
        "it does not begin at the left: {pill:?}"
    );
}

fn shares_the_row() {
    let page = open("en");
    let [narrow, _, wide, _] = WIDTHS.map(|(width, window)| {
        settle_at(&page, width, window);
        two_to_a_row(&page);
        let row = one_to_a_row(&page);
        no_state_yet(&page);
        row
    });
    // Else all four would have measured one width.
    assert!(
        wide > narrow + 50.0,
        "a wide column is not wider: {narrow}, {wide}"
    );
    issue_comes_and_goes(&page);
    words_on_a_wide_card(&page);
}

#[track_caller]
fn two_to_a_row(page: &Page) {
    let halves = measure(page, "task-halves");
    let (issue, pull_request) = (halves.issue(), halves.pull_request());
    expect_halves(issue, pull_request, halves.row());
    // The number stands on the same line as the title beside it.
    let (title, number) = (issue.text(), pull_request.text());
    assert!(
        is_near(title.top, number.top, 1.0),
        "{title:?} beside {number:?}"
    );
    assert!(
        is_near(title.bottom, number.bottom, 1.0),
        "{title:?} beside {number:?}"
    );

    let beside = measure(page, "task-art-pr");
    expect_halves(beside.artifact(), beside.pull_request(), beside.row());

    // With all three, the pull request has the second row for itself.
    let all = measure(page, "task-art-all");
    let (issue, artifact, pull_request) = (all.issue(), all.artifact(), all.pull_request());
    assert!(
        issue.edges.right <= artifact.edges.left + 1.0,
        "the issue is not before the artifact: {all:?}"
    );
    expect_halves(issue, artifact, all.row());
    assert!(
        pull_request.edges.top > issue.edges.bottom,
        "the pull request is not below the issue: {all:?}"
    );
    expect_whole_row(pull_request, all.row());
}

/// Gives back how wide the row is.
#[track_caller]
fn one_to_a_row(page: &Page) -> f64 {
    let alone = measure(page, "task-pr-only");
    expect_whole_row(alone.pull_request(), alone.row());
    expect_centered(alone.pull_request());

    // A number that fits.
    let number = measure(page, "task-issue-only");
    expect_whole_row(number.issue(), number.row());
    assert!(!number.issue().is_cut, "a number is cut: {number:?}");
    expect_centered(number.issue());
    expect(&pill(page, "task-issue-only", ISSUE)).to_have_text("#8");

    expect_cut_at_the_end(measure(page, "task-issue-long").issue());

    // An empty title shows the number, as a missing one does.
    expect(&pill(page, "task-issue-empty-title", ISSUE)).to_have_text("#13");

    let short = measure(page, "task-art-short");
    assert!(!short.artifact().is_cut, "a short name is cut: {short:?}");
    expect_centered(short.artifact());
    expect_cut_at_the_end(measure(page, "task-art-long").artifact());
    alone.row().width
}

/// A pull request whose state nobody knows shows its number and no word.
#[track_caller]
fn no_state_yet(page: &Page) {
    let untracked = pill(page, "task-untracked", PULL_REQUEST);
    expect(&untracked).to_have_attribute("data-pr-form", "bare");
    expect(&untracked).to_have_text("#305");
    expect(&untracked.locator("svg")).to_have_count(1);
}

/// Gives the card with an artifact and a pull request an issue, or takes it away.
#[track_caller]
fn set_issue(page: &Page, is_there: bool) {
    page.evaluate_with(
        "(isThere) => {
          const { board } = window.__zustandStores;
          const issue = {
            url: 'https://github.com/acme/web/issues/12', tracker: 'github', issue_id: '12', display_id: '#12',
            repository: 'acme/web', title: 'Joined',
          };
          board.setState({
            tasks: board.getState().tasks.map((task) => (
              task.id === 'task-art-pr' ? { ...task, issue_links: isThere ? [issue] : [] } : task
            )),
          });
        }",
        is_there,
    );
}

/// An issue that joins an artifact and a pull request moves the pull request to a row of its own, until it leaves again.
#[track_caller]
fn issue_comes_and_goes(page: &Page) {
    page.set_viewport_size(WINDOW.0, WINDOW.1);
    settle_at(page, "narrow", None);
    let issue = pill(page, "task-art-pr", ISSUE);
    let is_so = |compare: fn(&Edges, &Edges) -> bool| {
        let card = measure(page, "task-art-pr");
        match (&card.pull_request, &card.artifact) {
            (Some(pull_request), Some(artifact)) => compare(&pull_request.edges, &artifact.edges),
            _ => false,
        }
    };

    set_issue(page, true);
    expect(&issue).to_be_visible();
    poll(|| is_so(|pull_request, artifact| pull_request.top > artifact.bottom)).to_be(true);
    // A whole row has room for more than a half had.
    expect(&pill(page, "task-art-pr", PULL_REQUEST))
        .not()
        .to_have_attribute("data-pr-form", "bare");

    set_issue(page, false);
    expect(&issue).to_have_count(0);
    poll(|| is_so(|pull_request, artifact| is_near(pull_request.top, artifact.top, 1.0)))
        .to_be(true);
}

/// A wide card has room for the state of a pull request, alone or beside an artifact.
#[track_caller]
fn words_on_a_wide_card(page: &Page) {
    settle_at(page, "wide", None);
    let alone = pill(page, "task-pr-only", PULL_REQUEST);
    expect(&alone).to_have_attribute("data-pr-form", "word");
    expect(&alone).to_have_text(pattern("Checks$", ""));
    let beside = pill(page, "task-art-pr", PULL_REQUEST);
    expect(&beside).to_have_attribute("data-pr-form", "word");

    // Its box is a whole line high. One that is trimmed to its capital letters has about 8 pixels, and the same middle.
    let card = measure(page, "task-pr-only");
    let word = &card.pull_request().word;
    assert!(word.is_some(), "there is no word: {card:?}");
    let height = word.as_ref().map_or(0.0, |word| word.bottom - word.top);
    assert!(height >= 11.0, "the word is trimmed to {height} pixels");
}

fn long_words() {
    let page = open("ru");
    let alone = pill(&page, "task-pr-only", PULL_REQUEST);
    let half = pill(&page, "task-halves-long", PULL_REQUEST);
    let english = || pattern("Checks$", "");

    for (width, window) in WIDTHS {
        settle_at(&page, width, window);
        // Whatever form fits, a word that shows is the translated one.
        if alone.get_attribute("data-pr-form").as_deref() == Some("word") {
            expect(&alone).not().to_have_text(english());
        }
        // Half a row has room for the longest word only in a wide column.
        if width == "wide" {
            expect(&half).to_have_attribute("data-pr-form", "word");
            expect(&half).to_have_text(pattern("Конфликты$", ""));
        } else {
            expect(&half).to_have_attribute("data-pr-form", "icon");
            expect(&half).not().to_have_text(pattern("Конфликты", ""));
        }
    }

    page.set_viewport_size(WINDOW.0, WINDOW.1);
    settle_at(&page, "wide", None);
    expect(&alone).to_have_attribute("data-pr-form", "word");
    expect(&alone).not().to_have_text(english());
}
