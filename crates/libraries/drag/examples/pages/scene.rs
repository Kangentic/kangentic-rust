//! What `scenes.json` says, and what a line of a test changes in it. `examples/original/main.tsx` reads the same.

use std::collections::BTreeMap;
use std::rc::Rc;

use kangentic_drag::sorting::array_move;
use kangentic_drag::{AutoScroll, MoveStyle, Point};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Its component stays the same when the id changes.
    pub key: String,
    pub id: String,
    pub size: f64,
    pub traits: Vec<String>,
}

/// `id:size:trait:trait`
impl From<&str> for Item {
    fn from(text: &str) -> Self {
        let mut parts = text.split(':').map(str::to_owned);
        let id = parts.next().unwrap_or_default();
        Self {
            key: id.clone(),
            id,
            size: parts
                .next()
                .and_then(|size| size.parse().ok())
                .unwrap_or_default(),
            traits: parts.collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct List {
    pub id: String,
    pub is_across: bool,
    pub style: String,
    pub items: Vec<Item>,
}

#[derive(Debug, PartialEq, Deserialize)]
pub struct SceneList {
    id: String,
    #[serde(default)]
    across: bool,
    #[serde(default)]
    style: String,
    items: Vec<String>,
}

#[derive(Debug, PartialEq, Deserialize)]
pub struct Scroll {
    on: Option<bool>,
    edge: Option<(f64, f64)>,
    speed: Option<f64>,
}

impl Scroll {
    pub fn settings(&self) -> AutoScroll {
        let usual = AutoScroll::default();
        AutoScroll {
            enabled: self.on.unwrap_or(true),
            edge: self.edge.map_or(usual.edge, |(x, y)| Point::new(x, y)),
            acceleration: self.speed.unwrap_or(usual.acceleration),
        }
    }
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scene {
    #[serde(default)]
    frame: String,
    #[serde(default)]
    above: f64,
    /// Whether the lists are sorted too: by a `grip`, or `whole`.
    pub columns: Option<String>,
    /// Whether a list is a place to drop on.
    #[serde(default)]
    pub targets: bool,
    pub collision: Option<String>,
    pub distance: Option<f64>,
    #[serde(default)]
    pub mouse_only: bool,
    pub modifier: Option<String>,
    pub scroll: Option<Scroll>,
    pub overlay: Option<String>,
    #[serde(default)]
    pub hides: bool,
    move_style: Option<String>,
    #[serde(default)]
    pub grips: bool,
    /// Whether a drop changes nothing.
    #[serde(default)]
    pub stays: bool,
    pub on_start: Option<String>,
    pub on_end: Option<String>,
    lists: Vec<SceneList>,
}

impl Scene {
    pub fn move_style(&self) -> MoveStyle {
        match self.move_style.as_deref() {
            Some("rests-transformed") => MoveStyle::RestsTransformed,
            Some("exact") => MoveStyle::Exact,
            Some("rests-still") => MoveStyle::RestsStill,
            _ => MoveStyle::Plain,
        }
    }
}

pub fn scenes() -> BTreeMap<String, Rc<Scene>> {
    let scenes: serde_json::Result<BTreeMap<String, Scene>> =
        serde_json::from_str(include_str!("../scenes.json"));
    match scenes {
        Ok(scenes) => scenes
            .into_iter()
            .map(|(name, scene)| (name, Rc::new(scene)))
            .collect(),
        Err(error) => {
            dioxus::logger::tracing::error!("scenes.json: {error}");
            BTreeMap::new()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub frame: String,
    pub above: f64,
    pub copy: (String, String),
    pub lists: Vec<List>,
}

impl From<&Scene> for State {
    fn from(scene: &Scene) -> Self {
        let list = |list: &SceneList| List {
            id: list.id.clone(),
            is_across: list.across,
            style: list.style.clone(),
            items: list
                .items
                .iter()
                .map(|text| Item::from(text.as_str()))
                .collect(),
        };
        Self {
            frame: scene.frame.clone(),
            above: scene.above,
            copy: ("100%".to_owned(), "100%".to_owned()),
            lists: scene.lists.iter().map(list).collect(),
        }
    }
}

impl State {
    fn take(&mut self, id: &str) -> Option<Item> {
        self.lists.iter_mut().find_map(|list| {
            let at = list.items.iter().position(|item| item.id == id)?;
            Some(list.items.remove(at))
        })
    }

    fn put(&mut self, list: &str, at: usize, item: Item) {
        if let Some(list) = self.lists.iter_mut().find(|known| known.id == list) {
            list.items.insert(at.min(list.items.len()), item);
        }
    }

    /// Does what a line says, such as `remove b` or `move b right 0`.
    pub fn change(&mut self, line: &str) {
        let words: Vec<&str> = line.split(' ').collect();
        let (word, name) = (words.first().copied(), words.get(1).copied());
        let (word, name) = (word.unwrap_or_default(), name.unwrap_or_default());
        let rest = words.get(2..).unwrap_or_default();
        let part = |index: usize| rest.get(index).copied().unwrap_or_default();
        let place = |index: usize| part(index).parse().unwrap_or_default();
        match word {
            "above" => self.above = name.parse().unwrap_or_default(),
            "frame" => self.frame = words.get(1..).unwrap_or_default().join(" "),
            "copy" => self.copy = (name.to_owned(), part(0).to_owned()),
            "add" => self.put(name, place(0), Item::from(part(1))),
            "remove" => drop(self.take(name)),
            "move" => {
                if let Some(item) = self.take(name) {
                    self.put(part(0), place(1), item);
                }
            }
            "close" => self.lists.retain(|list| list.id != name),
            _ => {
                let mut items = self.lists.iter_mut().flat_map(|list| &mut list.items);
                let Some(item) = items.find(|item| item.id == name) else {
                    return;
                };
                match word {
                    "rename" => item.id = part(0).to_owned(),
                    "size" => item.size = part(0).parse().unwrap_or_default(),
                    "traits" => item.traits = rest.iter().map(|&word| word.to_owned()).collect(),
                    _ => dioxus::logger::tracing::error!("nobody knows {line}"),
                }
            }
        }
    }

    /// The list that has the item, or is it, and the place in it.
    fn place_of(&self, id: &str) -> Option<(usize, usize)> {
        self.lists.iter().enumerate().find_map(|(number, list)| {
            if list.id == id {
                return Some((number, list.items.len()));
            }
            let at = list.items.iter().position(|item| item.id == id)?;
            Some((number, at))
        })
    }

    pub fn dropped(&mut self, active: &str, over: &str) {
        let column = |id: &str| {
            let id = id.strip_prefix("column:")?;
            self.lists.iter().position(|list| list.id == id)
        };
        if active.starts_with("column:") {
            if let (Some(from), Some(to)) = (column(active), column(over)) {
                self.lists = array_move(&self.lists, from, to);
            }
            return;
        }
        let target = over.strip_prefix("column:").unwrap_or(over);
        let (Some(from), Some(to)) = (self.place_of(active), self.place_of(target)) else {
            return;
        };
        if active == over {
            return;
        }
        if from.0 == to.0 {
            if let Some(list) = self.lists.get_mut(from.0) {
                let last = list.items.len().saturating_sub(1);
                list.items = array_move(&list.items, from.1, to.1.min(last));
            }
        } else if let Some(list) = self.lists.get(to.0).map(|list| list.id.clone()) {
            self.change(&format!("move {active} {list} {}", to.1));
        }
    }
}
