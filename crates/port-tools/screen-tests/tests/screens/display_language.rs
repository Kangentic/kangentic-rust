//! The language of the app: the tab in the settings, the question about the restart that a change needs, and the notice that once offers
//! the language of the computer. No project is open, because the first one brings a checklist that takes every click.
use serde_json::{Value, json};

use crate::app::{launch_seeded, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Settings > Language > sits last in the Core tier, right after Notifications, with the Languages icon",
        place_of_the_tab,
    ),
    (
        "Settings > Language > holds one Display language card with one Language row",
        one_card,
    ),
    (
        "Settings > Language > lists each shipped language by its own name and code, and checks the current one",
        lists_the_languages,
    ),
    (
        "Settings > Language > filters on the code as well as the name",
        finds_by_code,
    ),
    (
        "Settings > Language > a filter that no language has leaves the field and no row, and the next one lists again",
        finds_nothing,
    ),
    (
        "Settings > Language > filters on the parenthesised code, which only the option detail carries",
        finds_by_code_in_brackets,
    ),
    (
        "Settings > Language > picking another language asks to restart, named in its own name, and Cancel changes nothing",
        cancel,
    ),
    (
        "Settings > Language > Escape on the restart question leaves the current language picked",
        escape,
    ),
    (
        "Settings > Language > Restart now saves the language and restarts in one call",
        restarts,
    ),
    (
        "Settings > Language > a second confirm while the restart is still pending reaches main once",
        restarts_once,
    ),
    (
        "Settings > Language > says so when the restart fails",
        restart_fails,
    ),
    (
        "Settings > Language > picking the current language asks nothing",
        same_language,
    ),
    (
        "Settings > Language > settings search finds the row by its card and its keywords",
        found_by_the_search,
    ),
    (
        "the first-launch language suggestion > offers the OS language in that language, with the question in English beneath",
        offers_the_language,
    ),
    (
        "the first-launch language suggestion > its button opens the restart prompt in the OS language, and Cancel records the answer",
        offer_cancelled,
    ),
    (
        "the first-launch language suggestion > Restart now from its prompt switches to the OS language",
        offer_taken,
    ),
    (
        "the first-launch language suggestion > closing it records the answer, so it never asks again",
        offer_closed,
    ),
    (
        "the first-launch language suggestion > leaving with it still open records no answer",
        offer_left_open,
    ),
    (
        "the first-launch language suggestion > raises nothing when there is no language to offer",
        no_offer,
    ),
    (
        "a session in another language > marks the document with its language and draws the restart prompt in it",
        in_chinese,
    ),
]);

const CHINESE: &str = "中文(简体)";
const CHINESE_ROW: &str = "中文(简体) (zh-cn)";
const TAIWANESE_ROW: &str = "中文(繁體) (zh-tw)";
const FRENCH_ROW: &str = "Français (fr)";
const RESTART_IN_CHINESE: &str = "立即重启";

struct App {
    page: Page,
}

impl App {
    /// The app with these languages.
    #[track_caller]
    fn with(languages: &[&str]) -> Self {
        Self::open(&json!({ "languages": languages }))
    }

    /// The app on a computer in Chinese, whose user has not been asked yet.
    #[track_caller]
    fn on_a_chinese_computer() -> Self {
        Self::open(&json!({ "languages": ["en", "zh-CN"], "offer": "zh-CN" }))
    }

    /// `languages` are those the app has, `current` is the one it runs in, `offer` the one of the computer, and `fails` says that no
    /// restart works.
    #[track_caller]
    fn open(how: &Value) -> Self {
        let seed = format!(
            "(({{ languages, current, offer, fails }}) => {{
              window.__mockShippedLocales = languages;
              window.__mockLanguageSuggestion = offer ?? null;
              window.__mockLanguageRestartRejects = fails === true;
              window.__mockPreConfigure((state) => {{
                state.config.displayLanguage = current ?? 'en';
                state.config.hasAnsweredLanguageSuggestion = !offer;
                state.config.onboardedProjectIds = [];
                return {{}};
              }});
            }})({how});"
        );
        Self {
            page: launch_seeded(&seed),
        }
    }

    fn at(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    fn field(&self) -> Locator {
        self.at("display-language")
    }

    fn options(&self) -> Locator {
        self.at("display-language-menu")
            .get_by_role(&Role::of("option"))
    }

    /// The question about the restart.
    fn question(&self) -> Locator {
        self.at("language-restart-confirm")
    }

    #[track_caller]
    fn open_tab(&self) {
        self.page.evaluate(
            "() => {
              const settings = window.__zustandStores.config.getState();
              settings.setLastSettingsTab('language');
              settings.setSettingsOpen(true);
            }",
        );
        expect(&self.at("setting-row-displayLanguage")).to_be_visible();
    }

    #[track_caller]
    fn open_list(&self) {
        self.at("display-language-toggle").click();
        expect(&self.at("display-language-menu")).to_be_visible();
    }

    #[track_caller]
    fn choose(&self, language: &str) {
        self.open_tab();
        self.open_list();
        self.at(&format!("display-language-option-{language}"))
            .click();
    }

    /// The languages with which the core was asked to start again.
    #[track_caller]
    fn restarts(&self) -> Value {
        self.page
            .evaluate("() => window.__mockLanguageRestartRequests ?? []")
    }

    /// The notice that offers the language of the computer. It stays until somebody answers.
    fn offer(&self) -> Locator {
        self.at("toast").having_text(CHINESE)
    }

    /// Whether the core knows that the user has answered the offer.
    #[track_caller]
    fn is_answered(&self) -> Value {
        self.page.evaluate(
            "async () => (await window.electronAPI.config.getGlobal()).hasAnsweredLanguageSuggestion",
        )
    }
}

fn place_of_the_tab() {
    let app = App::with(&["en"]);
    app.open_tab();
    let tabs: Vec<String> = serde_json::from_value(
        app.at("settings-tab-list")
            .locator(r#"[data-testid^="settings-tab-"]"#)
            .evaluate_all("(tabs) => tabs.map((tab) => tab.getAttribute('data-testid'))"),
    )
    .expect("a list of ids");
    let place = tabs
        .iter()
        .position(|tab| tab == "settings-tab-language")
        .expect("there is a tab for the language");
    // Without a project only the tabs of the whole app are there.
    assert_eq!(tabs[0], "settings-tab-accounts");
    assert_eq!(tabs[place - 1], "settings-tab-notifications");
    assert_eq!(tabs[place + 1], "settings-tab-workflows");
    let icon = app
        .at("settings-tab-language")
        .locator("svg.lucide-languages");
    expect(&icon).to_have_count(1);
}

fn one_card() {
    let app = App::with(&["en"]);
    app.open_tab();
    let card = app
        .page
        .get_by_role(&Role::named("region", "Display language"));
    expect(&card).to_contain_text("The language of menus, settings and dialogs.");
    expect(&card.get_by_test_id("setting-row-displayLanguage")).to_contain_text("Language");
    expect(&app.field()).to_have_value("English");
}

fn lists_the_languages() {
    let app = App::with(&["en", "zh-CN", "fr"]);
    app.open_tab();
    app.open_list();
    // The open list has the choice, so the field is free for a search.
    expect(&app.field()).to_have_value("");
    expect(&app.field()).to_have_attribute("placeholder", "Select display language");
    expect(&app.at("display-language-menu")).to_have_attribute("role", "listbox");
    expect(&app.options()).to_have_texts(&["English (en)", CHINESE_ROW, FRENCH_ROW]);

    let english = app.at("display-language-option-en");
    expect(&english).to_have_attribute("aria-selected", "true");
    expect(&english.locator("svg.lucide-check")).to_have_count(1);
    let french = app.at("display-language-option-fr");
    expect(&french).to_have_attribute("aria-selected", "false");
    expect(&french.locator("svg.lucide-check")).to_have_count(0);
}

fn finds_by_code() {
    let app = App::with(&["en", "zh-CN", "zh-TW", "fr"]);
    app.open_tab();
    app.field().fill("zh");
    expect(&app.options()).to_have_texts(&[CHINESE_ROW, TAIWANESE_ROW]);
}

fn finds_nothing() {
    let app = App::with(&["en", "zh-CN", "fr"]);
    app.open_tab();
    let field = app.field();
    let options = app.page.get_by_role(&Role::of("option"));
    field.fill("fr");
    expect(&options).to_have_texts(&[FRENCH_ROW]);
    field.fill("klingon");
    expect(&options).to_have_count(0);
    expect(&field).to_be_visible();
    expect(&field).to_have_value("klingon");
    field.fill("zh");
    expect(&options).to_have_texts(&[CHINESE_ROW]);
}

fn finds_by_code_in_brackets() {
    let app = App::with(&["en", "zh-CN", "zh-TW", "fr"]);
    app.open_tab();
    // No name and no code has the bracket. Only the end of the row does.
    app.field().fill("(zh");
    expect(&app.options()).to_have_texts(&[CHINESE_ROW, TAIWANESE_ROW]);
}

fn cancel() {
    let app = App::with(&["en", "fr"]);
    app.choose("fr");
    let question = app.question();
    expect(&question).to_be_visible();
    expect(&question).to_contain_text("Switch to Français?");
    expect(&question).to_contain_text("Kangentic restarts to change the language.");
    expect(&question.locator("svg.lucide-rotate-cw")).to_have_count(1);
    let cancel = question.get_by_test_id("language-restart-confirm-cancel");
    expect(&cancel).to_have_text("Cancel");
    expect(&question.get_by_test_id("language-restart-confirm-confirm"))
        .to_have_text("Restart now");
    cancel.click();

    expect(&question).to_have_count(0);
    expect(&app.field()).to_have_value("English");
    assert_eq!(app.restarts(), json!([]));
}

fn escape() {
    let app = App::with(&["en", "fr"]);
    app.choose("fr");
    expect(&app.question()).to_be_visible();
    expect(&app.field()).to_have_value("English");

    app.page.press("Escape");
    expect(&app.question()).to_have_count(0);
    app.open_list();
    expect(&app.at("display-language-option-en")).to_have_attribute("aria-selected", "true");
    expect(&app.at("display-language-option-fr")).to_have_attribute("aria-selected", "false");
    assert_eq!(app.restarts(), json!([]));
}

fn restarts() {
    let app = App::with(&["en", "fr"]);
    app.choose("fr");
    app.question()
        .get_by_role(&Role::named("button", "Restart now"))
        .click();
    expect(&app.question()).to_have_count(0);
    poll(|| app.restarts()).to_be(json!(["fr"]));
}

fn restarts_once() {
    let app = App::with(&["en", "fr"]);
    app.choose("fr");
    let question = app.question();
    expect(&question).to_be_visible();
    // The restart has no end, so the question stays for a second answer.
    app.page
        .evaluate("() => { window.__mockLanguageRestartHold = true; }");
    question
        .get_by_role(&Role::named("button", "Restart now"))
        .click();
    poll(|| app.restarts()).to_be(json!(["fr"]));
    expect(&question).to_be_visible();

    // Enter says yes too. A second request would be made during the press.
    app.page.press("Enter");
    settle_frames(&app.page, 2);
    assert_eq!(app.restarts(), json!(["fr"]));

    app.page
        .evaluate("() => { window.__mockLanguageRestartHoldRelease?.(); }");
    expect(&question).to_have_count(0);
    assert_eq!(app.restarts(), json!(["fr"]));
}

fn restart_fails() {
    let app = App::open(&json!({ "languages": ["en", "fr"], "fails": true }));
    app.choose("fr");
    app.question()
        .get_by_role(&Role::named("button", "Restart now"))
        .click();
    let toast = app.at("toast").having_text("Couldn't restart");
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("Restart Kangentic to apply the change.");
    expect(&app.field()).to_have_value("English");
}

fn same_language() {
    let app = App::with(&["en", "fr"]);
    app.choose("en");
    expect(&app.at("display-language-menu")).to_be_hidden();
    expect(&app.question()).to_have_count(0);
}

fn found_by_the_search() {
    let app = App::with(&["en"]);
    app.open_tab();
    app.at("settings-search").fill("display language");
    expect(&app.at("setting-row-displayLanguage")).to_be_visible();
    expect(&app.at("settings-search-count-language")).to_have_text("1");
}

fn offers_the_language() {
    let app = App::on_a_chinese_computer();
    let offer = app.offer();
    expect(&offer).to_have_count(1);
    expect(&offer.get_by_test_id("toast-title")).to_have_text("将显示语言更改为中文(简体)?");
    expect(&offer.get_by_test_id("toast-body"))
        .to_have_text("Change the display language to 中文(简体)?");
    let action = offer.get_by_test_id("toast-action");
    expect(&action).to_have_text("更改并重启");
    expect(&action.locator("svg.lucide-rotate-cw")).to_have_count(1);
}

fn offer_cancelled() {
    let app = App::on_a_chinese_computer();
    app.at("toast").get_by_test_id("toast-action").click();
    let question = app.at("language-suggestion-confirm");
    expect(&question).to_contain_text("切换到中文(简体)?");
    expect(&question).to_contain_text("Kangentic 将重启以更改语言。");
    expect(&question.get_by_role(&Role::named("button", RESTART_IN_CHINESE))).to_be_visible();
    question.get_by_role(&Role::named("button", "取消")).click();

    expect(&question).to_have_count(0);
    expect(&app.offer()).that_stays().to_have_count(0);
    poll(|| app.is_answered()).to_be(true);
    assert_eq!(app.restarts(), json!([]));
}

fn offer_taken() {
    let app = App::on_a_chinese_computer();
    app.at("toast").get_by_test_id("toast-action").click();
    app.at("language-suggestion-confirm")
        .get_by_role(&Role::named("button", RESTART_IN_CHINESE))
        .click();
    poll(|| app.restarts()).to_be(json!(["zh-CN"]));
    poll(|| app.is_answered()).to_be(true);
}

fn offer_closed() {
    let app = App::on_a_chinese_computer();
    app.offer().get_by_test_id("toast-dismiss").click();
    expect(&app.offer()).that_stays().to_have_count(0);
    poll(|| app.is_answered()).to_be(true);
    let next = app
        .page
        .evaluate("async () => (await window.electronAPI.language.getInfo()).suggestion");
    assert_eq!(next, Value::Null);
}

fn offer_left_open() {
    let app = App::on_a_chinese_computer();
    expect(&app.offer()).to_have_count(1);
    settle_frames(&app.page, 2);
    assert_eq!(app.is_answered(), false);

    // The core of the test forgets with the page. So what the page saves as it goes is kept in the browser.
    app.page.evaluate(
        "() => {
          const config = window.electronAPI.config;
          const save = config.set;
          config.set = (changes) => {
            if ('hasAnsweredLanguageSuggestion' in changes) sessionStorage.setItem('answered-while-leaving', 'yes');
            return save(changes);
          };
        }",
    );
    app.page.reload();
    expect(&app.offer()).to_have_count(1);
    let saved = app
        .page
        .evaluate("() => sessionStorage.getItem('answered-while-leaving')");
    assert_eq!(saved, Value::Null);
}

fn no_offer() {
    let app = App::with(&["en"]);
    expect(&app.at("settings-button")).to_be_visible();
    // Nothing else asks for the languages before the settings are open. So this is the app that looks for one to offer.
    let questions = || -> u32 {
        app.page
            .read("() => window.__mockLanguageGetInfoCalls ?? 0", ())
    };
    poll(questions).until(|count| *count >= 1);
    settle_frames(&app.page, 2);
    // An offer would stay, so this cannot miss one that came and went.
    expect(&app.at("toast")).that_stays().to_have_count(0);
}

fn in_chinese() {
    let app = App::open(&json!({ "languages": ["en", "zh-CN"], "current": "zh-CN" }));
    poll(|| app.page.evaluate("() => document.documentElement.lang")).to_be("zh-CN");
    app.open_tab();
    expect(&app.field()).to_have_value(CHINESE);
    app.open_list();
    app.at("display-language-option-en").click();
    let question = app.question();
    expect(&question).to_contain_text("切换到English?");
    expect(&question.get_by_role(&Role::named("button", RESTART_IN_CHINESE))).to_be_visible();
}
