//! Opens a link of a task, and says in its tip which click opens it where.

use std::rc::Rc;

use kangentic_shared_types::LinkClickTarget;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::pop_out::PopOutState;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::{Store, Subscription};
use kangentic_ui_utils_board::input::keybindings::{ClickModifiers, format_combo_segments};
use kangentic_ui_utils_text::links::link_open::{LinkActionPlan, LinkTarget, plan_link_actions};
use kangentic_ui_utils_text::links::task_link_browser::TaskLinkBrowsers;

use crate::reactive::{use_followed, use_store};

/// What links need of the window. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct Links {
    pub browsers: Rc<TaskLinkBrowsers>,
    pub config: Store<ConfigState>,
    pub sessions: Store<SessionState>,
    pub pop_outs: Store<PopOutState>,
    pub projects: Store<ProjectsState>,
    /// `shell.openExternal`: the default browser. Nobody waits for it.
    pub open_external: Rc<dyn Fn(&str)>,
    pub is_mac: bool,
}

/// One line of a link's tip: `TooltipRow`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LinkRow {
    pub id: LinkTarget,
    pub label: String,
    /// The click, as the caps the tip draws.
    pub keys: Vec<String>,
}

/// How the links of one task open now.
#[derive(Clone)]
pub struct LinkOpener {
    links: Links,
    task_id: Option<String>,
    plan: LinkActionPlan,
}

/// The opener for a task's links, or for links that belong to none. Its tip and its clicks follow the setting,
/// and whether the task has a Browser pane.
#[must_use]
pub fn use_link_opener(links: &Links, task_id: Option<&str>) -> LinkOpener {
    // Drawn again on a change. The opener reads both for itself.
    use_store(&links.config, |config| {
        config.config.link_click_target.clone()
    });
    let (browsers, shown) = (Rc::clone(&links.browsers), task_id.map(str::to_owned));
    use_followed(
        |changed| {
            let hear = || Rc::clone(&changed);
            let (config, sessions, pop_outs, projects, panes) =
                (hear(), hear(), hear(), hear(), hear());
            let panes = links.browsers.subscribe(move || panes());
            vec![
                links.config.subscribe(move |_, _| config()),
                links.sessions.subscribe(move |_, _| sessions()),
                links.pop_outs.subscribe(move |_, _| pop_outs()),
                links.projects.subscribe(move |_, _| projects()),
                Subscription::new(move || drop(panes)),
            ]
        },
        move || browsers.is_available(shown.as_deref()),
    );
    LinkOpener::new(links, task_id)
}

impl LinkOpener {
    #[must_use]
    pub fn new(links: &Links, task_id: Option<&str>) -> Self {
        let config = links.config.get();
        let click_opens = config.config.link_click_target.as_ref();
        let click_opens = click_opens
            .and_then(|target| target.known())
            .unwrap_or(LinkClickTarget::Default);
        Self {
            plan: plan_link_actions(
                click_opens,
                links.browsers.is_available(task_id),
                links.is_mac,
            ),
            task_id: task_id.filter(|id| !id.is_empty()).map(str::to_owned),
            links: links.clone(),
        }
    }

    /// The tip's lines, the plain click first.
    #[must_use]
    pub fn rows(&self) -> Vec<LinkRow> {
        let row = |action: kangentic_ui_utils_text::links::link_open::LinkAction| LinkRow {
            id: action.target,
            label: action.target.label().show(),
            keys: format_combo_segments(action.combo, self.links.is_mac),
        };
        self.plan.actions().into_iter().map(row).collect()
    }

    /// Opens the link where this click wants it. A click that means nothing here counts as a plain one.
    pub fn open(&self, url: &str, click: &ClickModifiers) {
        let target = self.plan.target_for(click);
        let target = target.unwrap_or_else(|| self.plan.actions()[0].target);
        let open_external = &self.links.open_external;
        if target == LinkTarget::KangenticBrowser
            && let Some(task_id) = &self.task_id
            && self
                .links
                .browsers
                .open(task_id, url, Rc::clone(open_external))
        {
            return;
        }
        open_external(url);
    }
}
