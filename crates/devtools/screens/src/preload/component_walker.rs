//! Which components are on the page, and which were drawn last.
//!
//! The original hooks into React's own developer tools. Dioxus has none, but it opens a `trace` span around each
//! drawing of a component, with the name in it. [`ComponentWalker::layer`] listens to those.
//!
//! Dioxus tells nobody which component drew an element, what its properties are, or what its hooks hold. So
//! `queryReactComponent` has no counterpart, and the tree always starts at the root of the app.

use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dioxus::core::{Runtime, ScopeId};
use serde::{Deserialize, Serialize};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::{Metadata, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

use crate::renderer::lag_recorder::iso;

const RENDER_RING_SIZE: usize = 100;

/// One drawing of a component: `ReactRenderRecord`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRecord {
    pub ts: String,
    pub fiber_name: String,
    /// Always missing. Dioxus does not keep where a component was written.
    pub file: Option<String>,
    pub duration_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TreeNode {
    pub name: String,
    /// Always missing. Dioxus keeps a key with the list it is in, not with the component.
    pub key: Option<String>,
    pub children: Vec<Self>,
}

/// The two clocks of a page. Functions, because what listens to spans has to be the same for every thread.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    /// `performance.now()`
    pub elapsed: fn() -> f64,
    /// `Date.now()`
    pub now: fn() -> f64,
}

struct Mounted {
    name: String,
    parent: Option<ScopeId>,
    /// Counts up with each component that comes.
    place: u64,
}

struct Drawn {
    /// `Date.now()`. It becomes a text only for one who asks, because a page draws often.
    at: f64,
    name: String,
    duration_ms: f64,
}

#[derive(Default)]
struct Components {
    mounted: HashMap<ScopeId, Mounted>,
    next_place: u64,
    renders: VecDeque<Drawn>,
}

/// The components in each one.
type Below = HashMap<ScopeId, Vec<(u64, ScopeId)>>;

impl Components {
    fn below(&self) -> Below {
        let mut below = Below::new();
        for (id, component) in &self.mounted {
            if let Some(parent) = component.parent {
                below
                    .entry(parent)
                    .or_default()
                    .push((component.place, *id));
            }
        }
        // Dioxus tells no order. It mounts what is inside one element from the last to the first, so this is the
        // order of the page until something is added.
        for children in below.values_mut() {
            children.sort_unstable_by_key(|(place, _)| Reverse(*place));
        }
        below
    }

    fn node(&self, below: &Below, id: ScopeId, depth_remaining: i64) -> Option<TreeNode> {
        let component = self.mounted.get(&id)?;
        let mut children = Vec::new();
        if depth_remaining > 0 {
            let inside = below.get(&id).into_iter().flatten();
            children
                .extend(inside.filter_map(|(_, id)| self.node(below, *id, depth_remaining - 1)));
        }
        Some(TreeNode {
            name: component.name.clone(),
            key: None,
            children,
        })
    }
}

/// Knows the components of a page from the moment its [`layer`](Self::layer) listens. A clone is the same one.
#[derive(Clone)]
pub struct ComponentWalker {
    components: Arc<Mutex<Components>>,
    clock: Clock,
}

/// Stands in the context of a component, and goes with it.
struct Presence {
    components: Arc<Mutex<Components>>,
    id: ScopeId,
}

impl Drop for Presence {
    fn drop(&mut self) {
        lock(&self.components).mounted.remove(&self.id);
    }
}

#[derive(Clone)]
struct PresenceContext {
    _presence: Rc<Presence>,
}

fn lock(components: &Mutex<Components>) -> MutexGuard<'_, Components> {
    components.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Card` of `kangentic_ui_board::card::Card`. A component drawn through a pointer to its function has no name, and is
/// `?` as in the original.
fn without_path(name: &str) -> &str {
    if name.starts_with("fn(") {
        return "?";
    }
    let path = name.split_once('<').map_or(name, |(path, _)| path);
    path.rfind("::").map_or(name, |end| &name[end + 2..])
}

/// The span that `VirtualDom::run_scope` of `dioxus-core` opens around a component's own function.
fn is_a_drawing(metadata: &Metadata<'_>) -> bool {
    metadata.is_span()
        && metadata.name() == "render"
        && metadata.target().starts_with("dioxus_core")
}

impl ComponentWalker {
    #[must_use]
    pub fn new(clock: Clock) -> Self {
        Self {
            components: Arc::default(),
            clock,
        }
    }

    /// `installRenderTracker()`: listens to the drawings. A component drawn before that is not known.
    pub fn layer<S>(&self) -> impl Layer<S> + use<S>
    where
        S: Subscriber + for<'span> LookupSpan<'span>,
    {
        Drawings(self.clone()).with_filter(filter_fn(is_a_drawing))
    }

    fn note_mounted(&self, name: &str) {
        let Some(runtime) = Runtime::try_current() else {
            return;
        };
        let Some(id) = runtime.try_current_scope_id() else {
            return;
        };
        {
            let mut components = lock(&self.components);
            if components.mounted.contains_key(&id) {
                return;
            }
            // A suspense boundary never says that it was drawn, so the next one above it counts.
            let mut parent = runtime.parent_scope(id);
            while let Some(above) = parent.filter(|above| !components.mounted.contains_key(above)) {
                parent = runtime.parent_scope(above);
            }
            let place = components.next_place;
            components.next_place += 1;
            let mounted = Mounted {
                name: name.to_owned(),
                parent,
                place,
            };
            components.mounted.insert(id, mounted);
        }
        let components = Arc::clone(&self.components);
        let _presence = Rc::new(Presence { components, id });
        runtime.provide_context(id, PresenceContext { _presence });
    }

    fn note_drawn(&self, name: String, started: f64) {
        let drawn = Drawn {
            at: (self.clock.now)(),
            name,
            duration_ms: (self.clock.elapsed)() - started,
        };
        let renders = &mut lock(&self.components).renders;
        renders.push_back(drawn);
        while renders.len() > RENDER_RING_SIZE {
            renders.pop_front();
        }
    }

    /// `reactTree`, from the root of the app. `None` before anything was drawn.
    ///
    /// Dioxus calls the app `root`. What it puts around it is not in the tree, and takes nothing of the depth.
    #[must_use]
    pub fn tree(&self, max_depth: i64) -> Option<TreeNode> {
        let components = lock(&self.components);
        let mounted = components.mounted.iter();
        let roots = mounted.filter(|(_, component)| component.name == "root");
        let (root, _) = roots.min_by_key(|(_, component)| component.place)?;
        components.node(&components.below(), *root, max_depth)
    }

    /// `recentRenders`: `slice(-limit)` of what was drawn, so all of it for `0`.
    #[must_use]
    pub fn recent_renders(&self, limit: i64) -> Vec<RenderRecord> {
        let renders = &lock(&self.components).renders;
        let count = usize::try_from(limit.unsigned_abs()).unwrap_or(usize::MAX);
        let skipped = if limit > 0 {
            renders.len().saturating_sub(count)
        } else {
            count
        };
        let record = |drawn: &Drawn| RenderRecord {
            ts: iso(drawn.at),
            fiber_name: drawn.name.clone(),
            file: None,
            duration_ms: drawn.duration_ms,
        };
        renders.iter().skip(skipped).map(record).collect()
    }
}

struct Drawings(ComponentWalker);

struct Drawing {
    name: String,
    started: f64,
}

/// The name in the span's `scope`.
#[derive(Default)]
struct Name(String);

impl Visit for Name {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "scope" {
            self.0 = without_path(&format!("{value:?}")).to_owned();
        }
    }
}

impl<S: Subscriber + for<'span> LookupSpan<'span>> Layer<S> for Drawings {
    // Dioxus opens the span right before it calls the component, with the component as the current one.
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        let Some(span) = context.span(id) else { return };
        let mut name = Name::default();
        attributes.record(&mut name);
        self.0.note_mounted(&name.0);
        let started = (self.0.clock.elapsed)();
        span.extensions_mut().insert(Drawing {
            name: name.0,
            started,
        });
    }

    fn on_exit(&self, id: &Id, context: Context<'_, S>) {
        let Some(span) = context.span(id) else { return };
        let drawing = span.extensions_mut().remove::<Drawing>();
        if let Some(drawing) = drawing {
            self.0.note_drawn(drawing.name, drawing.started);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drawing that belongs to no component has no place in the tree.
    #[test]
    fn a_drawing_outside_every_component_is_left_out() {
        fn page() -> dioxus::prelude::Element {
            dioxus::core::VNode::empty()
        }
        let walker = ComponentWalker::new(Clock {
            elapsed: || 0.0,
            now: || 0.0,
        });
        let dom = dioxus::core::VirtualDom::new(page);
        dom.in_runtime(|| walker.note_mounted("Card"));
        assert!(lock(&walker.components).mounted.is_empty());
    }
}
