use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_stores_board::screen::use_effect_on;

/// What the mascot does. Each is a sequence of the branding package's stylesheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverseerSequence {
    #[default]
    None,
    WaveOnce,
    BlinkLoop,
}

impl OverseerSequence {
    const fn class(self) -> &'static str {
        match self {
            Self::None => "",
            Self::WaveOnce => "overseer--wave-once",
            Self::BlinkLoop => "overseer--blink-loop",
        }
    }
}

/// Which pictures the package says a sequence needs: the part of its `animations.json` read here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MascotAnimations<'a> {
    pub rest_frame: &'a str,
    pub sequences: &'a [(OverseerSequence, &'a [&'a str])],
}

/// The package's own answer. A test holds it to `assets/mascot/animations.json`.
pub const MASCOT_ANIMATIONS: MascotAnimations<'static> = MascotAnimations {
    rest_frame: "rest",
    sequences: &[
        (OverseerSequence::None, &["rest"]),
        (OverseerSequence::BlinkLoop, &["rest", "blink"]),
        (OverseerSequence::WaveOnce, &["rest", "wave"]),
    ],
};

/// The pictures the mascot can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MascotFrame {
    Rest,
    Blink,
    Wave,
}

impl MascotFrame {
    pub const ALL: [Self; 3] = [Self::Rest, Self::Blink, Self::Wave];

    /// The package's name for it.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Blink => "blink",
            Self::Wave => "wave",
        }
    }

    const fn class(self) -> &'static str {
        match self {
            Self::Rest => "overseer-frame overseer-frame--rest block w-full h-full",
            Self::Blink => "overseer-frame overseer-frame--blink block w-full h-full",
            Self::Wave => "overseer-frame overseer-frame--wave block w-full h-full",
        }
    }

    const fn picture(self) -> Asset {
        match self {
            Self::Rest => asset!("/assets/mascot/overseer.svg"),
            Self::Blink => asset!("/assets/mascot/overseer-blink.svg"),
            Self::Wave => asset!("/assets/mascot/overseer-wave.svg"),
        }
    }
}

/// The pictures to draw for these sequences, each once and the resting one first. One the mascot has no picture for is
/// left out.
#[must_use]
pub fn mount_frames_for(
    contract: MascotAnimations<'_>,
    sequences: &[OverseerSequence],
) -> Vec<MascotFrame> {
    let named = sequences.iter().flat_map(|sequence| {
        let known = contract.sequences.iter().find(|(name, _)| name == sequence);
        known.map_or(&[][..], |(_, frames)| *frames)
    });
    let mut frames = Vec::new();
    for key in [&contract.rest_frame].into_iter().chain(named) {
        let frame = MascotFrame::ALL
            .into_iter()
            .find(|frame| frame.key() == *key);
        if let Some(frame) = frame.filter(|frame| !frames.contains(frame)) {
            frames.push(frame);
        }
    }
    frames
}

/// Whether every animation of the element takes no time, so that none ever tells that it ended.
fn is_every_track_instant(element: &web_sys::Element) -> bool {
    let style = page::window().and_then(|window| window.get_computed_style(element).ok().flatten());
    let Some(style) = style else {
        return false;
    };
    let value = |name: &str| style.get_property_value(name).unwrap_or_default();
    // The original asks this of the box around the pictures, which has no animation itself, so it always
    // stops here.
    if value("animation-name") == "none" {
        return false;
    }
    let is_instant = |track: &str| js_sys::parse_float(track) == 0.0;
    value("animation-duration").split(',').all(is_instant)
}

/// The app's mascot.
#[component]
pub fn OverseerMascot(
    /// How many pixels one of its own takes.
    scale: u32,
    #[props(default)] sequence: OverseerSequence,
    /// Plays once before `sequence`.
    intro: Option<OverseerSequence>,
    #[props(into, default)] class: String,
) -> Element {
    let root = use_element_ref();
    // Another intro plays again, so what is over belongs to one turn.
    let mut seen = use_hook(|| CopyValue::new((intro, 0_u32)));
    if seen().0 != intro {
        let turn = seen().1 + 1;
        seen.set((intro, turn));
    }
    let turn = seen().1;
    let mut over = use_signal(|| None::<u32>);
    let playing = intro.filter(|_| over() != Some(turn));
    use_effect_on((playing.is_some(), turn), {
        let root = root.clone();
        move |(is_playing, turn)| {
            if *is_playing && root.get().is_some_and(|root| is_every_track_instant(&root)) {
                over.set(Some(*turn));
            }
        }
    });
    let sequences: Vec<OverseerSequence> = [Some(sequence), intro].into_iter().flatten().collect();
    let frames = mount_frames_for(MASCOT_ANIMATIONS, &sequences);
    let sequence_class = playing.unwrap_or(sequence).class();
    rsx! {
        document::Stylesheet {
            // As in `ui-kit`: `dx` would rewrite it, and the first screen would show without it.
            href: asset!(
                "/assets/mascot/animations.css",
                AssetOptions::css().with_minify(false).with_static_head(true)
            ),
        }
        div {
            onmounted: move |event| root.keep(&event),
            class: "overseer {sequence_class} {class}",
            role: "img",
            "aria-label": t!("Pixel-art Kangentic mascot"),
            style: "width:{scale * 18}px",
            onanimationend: move |_| {
                if playing.is_some() {
                    over.set(Some(turn));
                }
            },
            for frame in frames {
                img {
                    key: "{frame.key()}",
                    src: frame.picture(),
                    alt: "",
                    "aria-hidden": "true",
                    draggable: "false",
                    class: frame.class(),
                }
            }
        }
    }
}
