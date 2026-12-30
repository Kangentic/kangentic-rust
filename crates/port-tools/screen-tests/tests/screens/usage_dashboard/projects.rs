//! The table with a row for each project, which is there when the figures are of all projects.
use super::App;
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};

struct Table {
    app: App,
    all: Locator,
    first_row: Locator,
    tokens_in: Locator,
}

impl Table {
    #[track_caller]
    fn open() -> Self {
        let app = App::on_usage(&[]);
        app.choose_all_projects();
        let all = app.get("per-project-table");
        expect(&all).timeout(10_000).to_be_visible();
        Self {
            first_row: app.get("per-project-row").first(),
            tokens_in: all.locator("th").having_text("Tokens In"),
            all,
            app,
        }
    }

    /// Clicks on the header of Tokens In, and looks at the row that comes first then.
    #[track_caller]
    fn click_tokens_in(&self, first: &str) {
        self.tokens_in.click();
        expect(&self.first_row).to_contain_text(first);
    }
}

/// A screen reader tells the order by `aria-sort`, which only the header has that sorts first.
pub fn sorts() {
    let table = Table::open();
    let tokens_in = &table.tokens_in;
    expect(tokens_in).not().to_have_some_attribute("aria-sort");
    // Numbers begin with the largest one, then comes the smallest, and then the order from before.
    table.click_tokens_in("Mock Project");
    expect(tokens_in).to_have_attribute("aria-sort", "descending");
    table.click_tokens_in("Other Project");
    expect(tokens_in).to_have_attribute("aria-sort", "ascending");
    table.click_tokens_in("Mock Project");
    expect(tokens_in).not().to_have_some_attribute("aria-sort");

    tokens_in.click();
    // Not by its text, which has a number as soon as it sorts too.
    let cost = table.all.locator(r#"th[data-column-key="metricValue"]"#);
    expect(&cost).to_contain_text("Cost");
    let page = &table.app.page;
    page.key_down("Shift");
    cost.click();
    page.key_up("Shift");
    expect(&table.app.get("sort-priority")).to_have_count(2);
    expect(&cost.get_by_test_id("sort-priority")).to_have_text("2");
    expect(tokens_in).to_have_attribute("aria-sort", "descending");
    expect(&cost).not().to_have_some_attribute("aria-sort");
}

pub fn header_says_what_it_is() {
    let table = Table::open();
    let tokens_in = &table.tokens_in;
    let tip = "Fresh input tokens across the turns in this range (cache reads counted separately) \
               Shift+Click adds a secondary sort";
    expect(tokens_in).to_have_accessible_description(tip);
    expect(tokens_in).to_have_accessible_name("Tokens In");
    tokens_in.hover();
    expect(&table.app.page.locator("[data-tooltip]")).to_have_text(tip);

    // The tip does not take the click. Only the second one moves the rows, so the arrow shows the first.
    tokens_in.click();
    expect(&tokens_in.locator("svg.lucide-arrow-down")).to_be_visible();
    expect(&table.first_row).to_contain_text("Mock Project");
    tokens_in.click();
    expect(&tokens_in.locator("svg.lucide-arrow-up")).to_be_visible();
    expect(&table.first_row).to_contain_text("Other Project");
}

pub fn files_and_waiting() {
    let table = Table::open();
    let cells = table.first_row.locator("td");
    expect(&table.first_row).to_contain_text("Mock Project");
    // The changed files stand after project, tokens in, tokens out, cost, share of the cost and lines.
    expect(&cells.nth(6)).to_have_text("47");

    let headers = table.all.locator("th");
    let texts = headers.all_text_contents();
    let place_of = |words: &str| {
        let place = texts.iter().position(|text| text.contains(words));
        place.expect("the table has this column")
    };
    let waiting = place_of("Avg Waiting");
    assert_eq!(waiting, place_of("Avg Active") + 1);
    expect(&headers.nth(waiting)).to_have_accessible_description(pattern(
        "Average time the agent waited on you per session",
        "",
    ));
    // 20 minutes over the 4 sessions whose activity was followed.
    expect(&cells.nth(waiting)).to_have_text("5m 0s");
}
