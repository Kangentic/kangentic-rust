//! Puts the map on a canvas and keeps it there: `useKnowledgeGraphScene.ts`. What it decides is in
//! [`crate::scene_host`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_graph_view::draw::Error;
use kangentic_graph_view::web::{GlSurface, InputListener, is_mac};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{KnowledgeGraphGranularity, KnowledgeGraphProjection};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page::{self, ElementRef, Frame, Listener, SizeWatch};
use kangentic_ui_helpers_text::registration::Registration;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use web_sys::wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlCanvasElement, KeyboardEvent};

use crate::active_clustering::region_at;
use crate::app::use_knowledge_graph_app;
use crate::knowledge_graph_scene::{KnowledgeGraphScene, SceneOptions};
use crate::scene_host::{Pane, RememberedCamera, SceneHost, ViewInputs};

/// Where the camera was when the last map went, kept by something that outlives the canvas.
pub type CameraMemory = Rc<RefCell<Option<RememberedCamera>>>;

/// Runs between the camera's step and the drawing of a frame. It may not ask the scene's handle for anything.
pub type OnFrame = Rc<dyn Fn(&KnowledgeGraphScene)>;

/// What the map is drawn from.
pub struct GraphSceneOptions {
    pub canvas: ElementRef,
    pub container: ElementRef,
    /// Another signature makes a new scene. Anything else of it is read then.
    pub projection: Shared<KnowledgeGraphProjection>,
    /// Whose regions tint the links.
    pub granularity: KnowledgeGraphGranularity,
    pub edge_color: String,
    pub on_frame: OnFrame,
    pub inputs: ViewInputs,
    pub camera_memory: Option<CameraMemory>,
}

struct SceneOnPage {
    host: RefCell<SceneHost>,
    on_frame: RefCell<OnFrame>,
    frame: RefCell<Option<Frame>>,
    container: ElementRef,
    screens: Screens,
}

impl SceneOnPage {
    fn pane(&self) -> Pane {
        let size = |read: fn(&WebElement) -> i32| self.container.get().as_ref().map_or(0, read);
        Pane {
            width: f64::from(size(WebElement::client_width)),
            height: f64::from(size(WebElement::client_height)),
            device_pixel_ratio: device_pixel_ratio(),
        }
    }

    /// Does something with the camera, and starts the frames if it asked for one.
    fn change<Answer>(self: &Rc<Self>, change: impl FnOnce(&mut SceneHost, Pane, f64) -> Answer) -> Answer {
        let answer = change(&mut self.host.borrow_mut(), self.pane(), page::now());
        if self.host.borrow().is_running() && self.frame.borrow().is_none() {
            self.wait_for_frame();
        }
        answer
    }

    fn wait_for_frame(self: &Rc<Self>) {
        let here = Rc::downgrade(self);
        // The frame that runs now stays until it is over.
        self.frame.replace(Frame::new(move || {
            if let Some(here) = here.upgrade() {
                here.draw();
            }
        }));
    }

    fn draw(self: &Rc<Self>) {
        let _screens = self.screens.enter();
        let on_frame = Rc::clone(&self.on_frame.borrow());
        let goes_on = {
            let mut host = self.host.borrow_mut();
            host.step(page::now(), |scene| on_frame(scene));
            host.is_running()
        };
        if goes_on {
            self.wait_for_frame();
        } else {
            self.frame.replace(None);
        }
    }
}

fn device_pixel_ratio() -> f64 {
    page::window().map_or(1.0, |window| window.device_pixel_ratio())
}

/// The map on its canvas, for the component that draws around it.
#[derive(Clone)]
pub struct KnowledgeGraphSceneHandle {
    page: Rc<SceneOnPage>,
    /// Counts the maps this canvas has shown, and is `None` before the first one and when there is no WebGL. It goes
    /// into the list of an effect that writes into the scene.
    pub scene: Option<usize>,
    /// WebGL is not to be had here. There is no lesser map, so the screen says so.
    pub is_unavailable: bool,
}

impl PartialEq for KnowledgeGraphSceneHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.page, &other.page)
            && self.scene == other.scene
            && self.is_unavailable == other.is_unavailable
    }
}

impl KnowledgeGraphSceneHandle {
    /// Changes the scene and draws it again. Nothing happens when there is none.
    pub fn change_scene(&self, change: impl FnOnce(&mut KnowledgeGraphScene)) {
        self.page.change(|host, _, now| {
            if let Some(scene) = host.scene_mut() {
                change(scene);
            }
            host.request_render(now);
        });
    }

    /// Reads the scene as it is now.
    pub fn read_scene<Answer>(&self, read: impl FnOnce(&KnowledgeGraphScene) -> Answer) -> Option<Answer> {
        self.page.host.borrow().scene().map(read)
    }

    pub fn request_render(&self) {
        self.page.change(|host, _, now| host.request_render(now));
    }

    /// Flies back to the first view.
    pub fn reset_view(&self) {
        self.page.change(SceneHost::reset_view);
    }

    /// A drag turns around this node, or around the map.
    pub fn set_orbit_anchor(&self, index: Option<usize>) {
        self.page.change(|host, _, now| host.set_orbit_anchor(index, now));
    }

    /// Flies to these nodes.
    pub fn frame_nodes(&self, indices: &[usize]) {
        self.page
            .change(|host, pane, now| host.frame_nodes(indices, pane, now));
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Build {
    /// How many scenes were tried.
    count: usize,
    has_scene: bool,
}

/// Keeps the map on the canvas while the component lives.
pub fn use_knowledge_graph_scene(options: GraphSceneOptions) -> KnowledgeGraphSceneHandle {
    let GraphSceneOptions {
        canvas,
        container,
        projection,
        granularity,
        edge_color,
        on_frame,
        inputs,
        camera_memory,
    } = options;
    let app = use_knowledge_graph_app();
    let outside = use_outside();
    let world_extent = inputs.world_extent;
    let insets = inputs.insets;
    let here = use_hook(|| {
        Rc::new(SceneOnPage {
            host: RefCell::new(SceneHost::new(inputs.clone())),
            on_frame: RefCell::new(Rc::clone(&on_frame)),
            frame: RefCell::default(),
            container: container.clone(),
            screens: Screens::here(),
        })
    });
    let mut build = use_signal(Build::default);
    // Before the effects, so that it is said before they end.
    let is_gone = use_hook(|| Rc::new(Cell::new(false)));
    {
        let is_gone = Rc::clone(&is_gone);
        use_drop(move || is_gone.set(true));
    }

    here.host.borrow_mut().set_inputs(inputs);
    here.on_frame.replace(on_frame);

    {
        let here = Rc::clone(&here);
        use_effect_on(world_extent.to_bits(), move |_| {
            here.host.borrow_mut().follow_extent();
        });
    }

    {
        let (here, canvas, edge_color) = (Rc::clone(&here), canvas.clone(), edge_color.clone());
        use_effect_on(projection.signature.clone(), move |signature| {
            let canvas: HtmlCanvasElement = canvas.get()?.dyn_into().ok()?;
            let container = here.container.get()?;
            // Before the canvas gets its WebGL, so that a terminal that comes in the same frame counts it.
            let place = app.webgl.reserve_context("knowledge-graph");
            let options = SceneOptions {
                nodes: &projection.nodes,
                edges: &projection.edges,
                edge_color: &edge_color,
                region_of: &|node| region_at(node, granularity),
            };
            let made = KnowledgeGraphScene::new(&options, device_pixel_ratio(), |layers| {
                Ok(Box::new(GlSurface::new(&canvas, layers)?))
            });
            let count = build.peek().count + 1;
            build.set(Build {
                count,
                has_scene: made.is_ok(),
            });
            let scene = match made {
                Ok(scene) => scene,
                Err(error) => {
                    drop(place);
                    // No WebGL is the computer's, and no mistake of ours.
                    if matches!(error, Error::Program(_)) {
                        let caught = CaughtError {
                            name: Some("Error".to_owned()),
                            message: error.to_string(),
                            ..CaughtError::default()
                        };
                        outside.report_renderer_failure("knowledge_graph", "scene_build", &caught);
                    }
                    tracing::warn!(
                        "[knowledge-graph] WebGL unavailable; the map cannot be drawn here: {error}"
                    );
                    return None;
                }
            };
            here.change(|host, pane, now| {
                let remembered = camera_memory.as_ref().and_then(|memory| memory.borrow().clone());
                host.arrive(scene, signature, remembered.as_ref(), pane, is_mac(), now);
            });
            Some(OnCanvas {
                _input: listen_to_input(&here, &canvas),
                _restored: {
                    let here = Rc::clone(&here);
                    // Its drawing is back, and nothing else asks for a frame.
                    Listener::bubble(&canvas, "webglcontextrestored", move |_| {
                        here.change(|host, _, now| host.request_render(now));
                    })
                },
                _size: watch_size(&here, &container),
                here,
                camera_memory,
                is_gone,
                place: Some(place),
            })
        });
    }

    {
        let here = Rc::clone(&here);
        use_effect_on(edge_color, move |edge_color| {
            here.change(|host, _, now| {
                if let Some(scene) = host.scene_mut() {
                    scene.set_edge_color(edge_color);
                }
                host.request_render(now);
            });
        });
    }

    {
        let here = Rc::clone(&here);
        use_effect_on(insets, move |_| here.change(SceneHost::aim));
    }

    {
        let here = Rc::clone(&here);
        use_effect_on((), move |()| {
            canvas.get().map(|canvas| listen_to_keys(&here, &canvas))
        });
    }

    let Build { count, has_scene } = build();
    KnowledgeGraphSceneHandle {
        page: here,
        scene: has_scene.then_some(count),
        is_unavailable: count > 0 && !has_scene,
    }
}

/// A map on the canvas, until it is dropped.
struct OnCanvas {
    _input: InputListener,
    _restored: Listener,
    _size: Option<SizeWatch>,
    here: Rc<SceneOnPage>,
    camera_memory: Option<CameraMemory>,
    is_gone: Rc<Cell<bool>>,
    place: Option<Registration>,
}

impl Drop for OnCanvas {
    fn drop(&mut self) {
        let frame = self.here.frame.take();
        drop(frame);
        let left = self.here.host.borrow_mut().leave();
        if let Some((scene, remembered)) = left {
            if let Some(memory) = &self.camera_memory {
                memory.replace(Some(remembered));
            }
            // The next map is drawn on the same canvas and with the same context. Only when the canvas goes too is it
            // given back, and else the browser would keep it for a while.
            if self.is_gone.get() {
                scene.lose_context();
            }
        }
        // Last, so nobody gets a place that is not free yet.
        drop(self.place.take());
    }
}

fn listen_to_input(here: &Rc<SceneOnPage>, canvas: &HtmlCanvasElement) -> InputListener {
    let here = Rc::downgrade(here);
    InputListener::new(canvas, move |input| {
        here.upgrade()
            .is_some_and(|here| here.change(|host, _, now| host.input(input, now)))
    })
}

fn watch_size(here: &Rc<SceneOnPage>, container: &WebElement) -> Option<SizeWatch> {
    let here = Rc::downgrade(here);
    let watched = container.clone();
    let watch = SizeWatch::new(move || {
        let (Some(here), Some((width, height))) = (here.upgrade(), content_size(&watched)) else {
            return;
        };
        here.change(|host, pane, now| host.resized(width, height, pane, now));
    })?;
    watch.watch(container);
    Some(watch)
}

/// The size an observer tells of, with its fractions. The container has no padding and no border.
fn content_size(element: &WebElement) -> Option<(f64, f64)> {
    let style = page::window()?.get_computed_style(element).ok()??;
    let length = |name| {
        let length = style.get_property_value(name).ok()?;
        length.strip_suffix("px")?.parse().ok()
    };
    Some((length("width")?, length("height")?))
}

/// The keys that fly, while the canvas has the keyboard.
struct FlyKeys {
    here: Rc<SceneOnPage>,
    _listeners: [Listener; 3],
}

impl Drop for FlyKeys {
    fn drop(&mut self) {
        self.here.host.borrow_mut().let_keys_go();
    }
}

fn listen_to_keys(here: &Rc<SceneOnPage>, canvas: &WebElement) -> FlyKeys {
    let (down, up, blurred) = (Rc::clone(here), Rc::clone(here), Rc::clone(here));
    FlyKeys {
        here: Rc::clone(here),
        _listeners: [
            Listener::bubble(canvas, "keydown", move |event| {
                let Some(event) = event.dyn_ref::<KeyboardEvent>() else {
                    return;
                };
                // A shortcut. On a Mac a letter that goes up while Cmd is held is not even told.
                if event.ctrl_key() || event.meta_key() || event.alt_key() {
                    return;
                }
                if down.change(|host, _, now| host.key_down(&event.key(), now)) {
                    event.prevent_default();
                }
            }),
            Listener::bubble(canvas, "keyup", move |event| {
                if let Some(event) = event.dyn_ref::<KeyboardEvent>() {
                    up.host.borrow_mut().key_up(&event.key());
                }
            }),
            // Else it would fly on for good.
            Listener::bubble(canvas, "blur", move |_| blurred.host.borrow_mut().let_keys_go()),
        ],
    }
}
