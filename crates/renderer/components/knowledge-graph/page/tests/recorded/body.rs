//! What the whole graph gives its map, its controls and the panel on the right, after each choice.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_shared_types::{KnowledgeGraphGranularity, KnowledgeGraphRelatedTask};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_knowledge_graph::knowledge_graph_body::{
    KnowledgeGraphBody, Lights, MapChoices, MapOffers, Opening, ShownMap, ask_options, back_target,
    neighbors_of, opening_of, region_entries, use_lights,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::active_clustering::resolve_clustering;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::use_graph_view::{
    GraphView, use_graph_view,
};
use kangentic_ui_knowledge_graph::knowledge_graph_chat::open_knowledge_graph_conversation::open_knowledge_graph_conversation;
use kangentic_ui_knowledge_graph::panel::knowledge_graph_controls::KnowledgeGraphFacets;
use kangentic_ui_knowledge_graph::panel::knowledge_graph_node_detail::KnowledgeGraphDetailBackTarget;
use kangentic_ui_stores::Shared;
use serde_json::{Value, json};

use crate::load;
use crate::markup::assert_drawn_with;
use crate::quiet_app::QuietApp;

/// The first of January of 2026, which the recording was told it is.
const NOW: f64 = 1_767_225_600_000.0;

#[derive(Clone, Props)]
struct PlayProps {
    data: Rc<Value>,
    steps: Rc<Vec<Value>>,
    seen: Rc<RefCell<Vec<Value>>>,
}

impl PartialEq for PlayProps {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Plays all steps in the one time it is drawn. Each of them is a hook of its own.
#[expect(non_snake_case, reason = "a component")]
fn Play(PlayProps { data, steps, seen }: PlayProps) -> Element {
    let quiet = use_hook(|| QuietApp::new(&data, Rc::default()));
    let has_board = data["reveals"] == json!(true);
    let mut choices = None;
    let mut now = None;
    let first = look(&quiet, &mut choices, &mut now, has_board);
    let mut all = vec![first];
    for step in steps.iter() {
        if step.get("open").or_else(|| step.get("retry")).is_some() {
            all.push(told(&quiet, now.as_ref().unwrap(), step, has_board));
            continue;
        }
        if let Some(choices) = &mut choices {
            choose(choices, step);
        }
        quiet.fill(&step["set"]);
        all.push(look(&quiet, &mut choices, &mut now, has_board));
    }
    seen.replace(all);
    rsx! {}
}

/// What a click has to go by.
struct Now {
    map: ShownMap,
    view: GraphView,
    left: Option<Shared<IndexSet<usize>>>,
    granularity: KnowledgeGraphGranularity,
}

/// What a click on a task, or on asking again, tells the app, and the windows after it.
fn told(quiet: &QuietApp, now: &Now, step: &Value, has_board: bool) -> Value {
    let graph = quiet.app.graph.get();
    let mut told = Value::Null;
    if let Some(turn_id) = step.get("retry") {
        let options = ask_options(&now.map, now.left.as_deref(), now.granularity);
        told = json!({
            "retries": turn_id,
            "granularity": options.granularity,
            "scopeDocKeys": options.scope_doc_keys,
        });
    } else {
        let mut tasks = graph
            .thread
            .iter()
            .flat_map(|turn| turn.related.iter().flatten().chain(&turn.rows));
        let task = tasks.nth(place(&step["open"]).unwrap()).unwrap().clone();
        match opening_of(&now.map, &now.view, graph.project_id.clone(), task) {
            Some(Opening::Conversation(conversation)) => {
                open_knowledge_graph_conversation(&quiet.app.windows, conversation);
            }
            Some(Opening::Board(task)) if has_board => {
                told = json!({ "reveals": task.task_id, "projectId": task.project_id });
            }
            _ => {}
        }
    }
    let windows = quiet.app.windows.get();
    let windows = windows.windows.values();
    let windows = windows.map(|shown| {
        json!([
            shown.session_id,
            shown.scroll_to_turn_uuid,
            shown.project_id
        ])
    });
    json!({ "told": told, "windows": windows.collect::<Vec<_>>() })
}

fn place(value: &Value) -> Option<usize> {
    value.as_u64().and_then(|index| usize::try_from(index).ok())
}

fn choose(choices: &mut MapChoices, step: &Value) {
    let (name, value) = step.as_object().unwrap().iter().next().unwrap();
    match name.as_str() {
        "select" => choices.select(place(value)),
        "neighbor" => choices.follow_neighbor(place(value).unwrap()),
        "back" => choices.go_back(),
        "explore" => choices.explore(),
        "unexplore" => choices.explore_from = None,
        "granularity" => choices.granularity = serde_json::from_value(value.clone()).unwrap(),
        "color" => choices.color_mode = serde_json::from_value(value.clone()).unwrap(),
        "facets" => {
            choices.facets = KnowledgeGraphFacets {
                hidden_regions: serde_json::from_value(value["hidden"].clone()).unwrap(),
                since: serde_json::from_value(value["since"].clone()).unwrap(),
                outcome: serde_json::from_value(value["outcome"].clone()).ok(),
            }
        }
        "set" => {}
        other => unreachable!("there is no step {other}"),
    }
}

fn look(
    quiet: &QuietApp,
    known: &mut Option<MapChoices>,
    now: &mut Option<Now>,
    has_board: bool,
) -> Value {
    let graph = &quiet.app.graph;
    let view = use_graph_view(graph);
    let (thread, focused) = use_store(graph.store(), |state| {
        (state.thread.clone(), state.focused_turn_id.clone())
    });
    let picked = thread
        .iter()
        .find(|turn| Some(&turn.id) == focused.as_ref());
    let turn = picked.or_else(|| thread.last());
    let turn_id = turn.map(|turn| turn.id.as_str());
    let projection = view
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.projection.clone());
    let offers = Shared::new(MapOffers::of(projection.as_deref(), NOW));
    let choices = known.get_or_insert_with(|| MapChoices::new(turn_id, &projection));
    choices.heal(turn_id, &projection, &offers);
    let map = ShownMap {
        snapshot: view.snapshot.clone(),
        offers,
        now_ms: NOW,
    };
    let lights = use_lights(&map, choices, turn);
    *now = Some(Now {
        map: map.clone(),
        view: view.clone(),
        left: lights.left.clone(),
        granularity: choices.granularity,
    });
    if projection.is_none() {
        return Value::Null;
    }
    let is_chat_open = !thread.is_empty();
    let detail = detail(&map, &view, choices, is_chat_open);
    let tasks = thread
        .iter()
        .flat_map(|turn| turn.related.iter().flatten().chain(&turn.rows));
    let can_open = |task: &KnowledgeGraphRelatedTask| map.can_open(task, has_board);
    let opens = (is_chat_open && detail.is_null()).then(|| tasks.map(can_open).collect::<Vec<_>>());
    shown(&map, &view, choices, &lights, &detail, opens.as_ref())
}

fn detail(map: &ShownMap, view: &GraphView, choices: &MapChoices, is_chat_open: bool) -> Value {
    let projection = map
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.projection.as_ref());
    let selected = choices
        .selected
        .and_then(|index| Some((index, map.nodes().get(index)?)));
    let Some((projection, (index, node))) = projection.zip(selected) else {
        return Value::Null;
    };
    let clustering = resolve_clustering(&projection.clusterings, choices.granularity);
    let region = clustering
        .regions
        .iter()
        .find(|region| region.id == clustering.region_of(node));
    let neighbors = neighbors_of(projection, index);
    let back = back_target(choices, map.nodes(), is_chat_open).map(|target| match target {
        KnowledgeGraphDetailBackTarget::Conversation(title) => json!(["conversation", title]),
        KnowledgeGraphDetailBackTarget::PreviousConversation => {
            json!(["previous-conversation", null])
        }
        KnowledgeGraphDetailBackTarget::Chat => json!(["chat", null]),
    });
    json!({
        "node": node.doc_key,
        "region": region.map(|region| &region.label),
        "neighbors": neighbors.iter().map(|near| json!([near.index, near.similarity])).collect::<Vec<_>>(),
        "back": back,
        "project": view.node_project_ids.as_ref().and_then(|owners| owners.get(index)),
    })
}

fn shown(
    map: &ShownMap,
    view: &GraphView,
    choices: &MapChoices,
    lights: &Lights,
    detail: &Value,
    opens: Option<&Vec<bool>>,
) -> Value {
    let projection = map
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.projection.as_ref());
    let clusterings = projection.map(|projection| projection.clusterings.as_slice());
    let names = view.region_project_names.as_ref();
    let regions = region_entries(
        resolve_clustering(clusterings.unwrap_or_default(), choices.granularity),
        map.nodes(),
        names.and_then(|names| names.get(&choices.granularity)),
    );
    let regions = regions
        .iter()
        .map(|region| json!([region.id, region.label, region.count, region.group]));
    let strengths = lights.strengths.as_ref().map(|lit| {
        lit.iter()
            .map(|(index, strength)| json!([index, strength]))
            .collect::<Vec<_>>()
    });
    json!({
        "highlighted": lights.highlighted.as_deref(),
        "strengths": strengths,
        "ringed": lights.ringed.as_deref(),
        "focus": lights.focus.as_deref(),
        "framing": lights.framing.as_deref(),
        "selected": choices.selected,
        "granularity": choices.granularity,
        "colorMode": choices.color_mode,
        "hidden": choices.facets.hidden_regions,
        "since": choices.facets.since,
        "outcome": choices.facets.outcome.map_or(json!("any"), |outcome| json!(outcome)),
        "availability": map.offers.facets,
        "regions": regions.collect::<Vec<_>>(),
        "granularities": map.offers.granularities,
        "colorModes": map.offers.color_modes,
        "detail": detail,
        "opens": opens,
    })
}

#[test]
fn without_a_map_to_show() {
    for case in load("body") {
        assert_drawn_with(&case, case.argument(0), || {
            rsx! {
                KnowledgeGraphBody { onchooseansweragent: |()| {}, onrevealtask: |_| {}, onopensettings: |()| {} }
            }
        });
    }
}

#[test]
fn what_a_choice_does_to_the_map() {
    for case in load("body-map") {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let props = PlayProps {
            data: Rc::new(case.argument(0)),
            steps: Rc::new(case.argument(1)),
            seen: Rc::clone(&seen),
        };
        VirtualDom::new_with_props(Play, props).rebuild_in_place();
        case.assert_returns(&*seen.borrow());
    }
}
