//! The first steps and the language prompt, beside the originals. `fixtures/record/first-steps.ts` has the inputs.
//! The other cases are those of `overseer-mascot-frames.test.ts` in `tests/unit/` and `display-language.spec.ts` in
//! `tests/ui/`.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

use std::path::Path;
use std::{fs, io};

use kangentic_i18n::Locale;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{OnboardingStepKey, Swimlane};
use kangentic_ui_artifacts::language::use_language_restart::LanguageRestart;
use kangentic_ui_artifacts::onboarding::overseer_mascot::{
    MASCOT_ANIMATIONS, MascotAnimations, MascotFrame, OverseerSequence, mount_frames_for,
};
use kangentic_ui_artifacts::onboarding::use_walkthrough_activation::StepOpens;
use kangentic_ui_artifacts::onboarding::walkthrough_place::{
    CalloutPlace, Rect, place_callout, place_unanchored_callout,
};
use kangentic_ui_artifacts::onboarding::walkthrough_steps::{WALKTHROUGH_STEPS, resolve_next_step};
use kangentic_ui_stores::Shared;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use shared::Queue;

mod shared;

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn a_step_says_and_opens_what_the_original_does() {
    let app = Queue::default().app();
    for case in load(CRATE, "first-steps") {
        let swimlanes: Vec<Swimlane> = case.argument(0);
        let swimlanes: Vec<_> = swimlanes.into_iter().map(Shared::new).collect();
        let lane = app.app.elsewhere.auto_spawn_lane(&swimlanes);
        let lane = lane.as_deref();
        let steps = WALKTHROUGH_STEPS.map(|step| {
            let opens = match step.opens(&swimlanes, lane) {
                StepOpens::ProjectSettings(tab) => json!(["settings", tab]),
                StepOpens::BoardManager(lane) => json!(["board manager", lane]),
                StepOpens::NewTask => json!(["new task"]),
                StepOpens::Nothing => Value::Null,
            };
            json!([
                step.key,
                step.opens_dialog,
                opens,
                step.target_selector(&swimlanes, lane),
                step.shown_label(lane),
                step.description.show(),
                step.callout_title(lane),
                step.callout_body(lane),
            ])
        });
        case.assert_returns(&steps);
    }
}

#[test]
fn the_next_step_is_the_first_after_this_one_that_is_not_done() {
    for case in load(CRATE, "next-step") {
        let done: String = case.argument(0);
        let after: Option<OnboardingStepKey> = case.argument(1);
        let done: Vec<OnboardingStepKey> = WALKTHROUGH_STEPS
            .iter()
            .zip(done.chars())
            .filter(|(_, digit)| *digit == '1')
            .map(|(step, _)| step.key)
            .collect();
        let next = resolve_next_step(|key| done.contains(&key), after);
        case.assert_returns(&next.map(|step| step.key));
    }
}

fn rect(value: &Value) -> Rect {
    let side = |name: &str| value[name].as_f64().unwrap();
    Rect {
        left: side("left"),
        top: side("top"),
        width: side("width"),
        height: side("height"),
    }
}

fn rects(value: &Value) -> Vec<Rect> {
    value.as_array().unwrap().iter().map(rect).collect()
}

/// `JSON.stringify` writes a whole number without a point.
fn plain(place: CalloutPlace) -> Value {
    json!({
        "left": kangentic_shared_types::Number::from(place.left),
        "top": kangentic_shared_types::Number::from(place.top),
    })
}

#[test]
fn a_hint_goes_where_the_original_puts_it() {
    for case in load(CRATE, "hint-beside") {
        let place = place_callout(
            rect(case.raw_argument(0).unwrap()),
            &rects(case.raw_argument(1).unwrap()),
            case.argument(2),
        );
        case.assert_returns(&plain(place));
    }
    for case in load(CRATE, "hint-alone") {
        let place =
            place_unanchored_callout(&rects(case.raw_argument(0).unwrap()), case.argument(1));
        case.assert_returns(&plain(place));
    }
}

/// A picture that is not drawn leaves the mascot invisible once its animation ends, and nothing else would say so.
#[test]
fn the_mascot_draws_the_pictures_its_sequences_need() {
    use MascotFrame::{Blink, Rest, Wave};
    use OverseerSequence::{BlinkLoop, None, WaveOnce};
    let only_blinks: &[(OverseerSequence, &[&str])] = &[(BlinkLoop, &["blink"])];
    let looks_too: &[(OverseerSequence, &[&str])] = &[(BlinkLoop, &["blink", "look", "step-a"])];
    let of = |sequences, asked: &[OverseerSequence]| {
        let rest_frame = "rest";
        mount_frames_for(
            MascotAnimations {
                rest_frame,
                sequences,
            },
            asked,
        )
    };
    assert_eq!(of(only_blinks, &[BlinkLoop]), [Rest, Blink]);
    assert_eq!(of(looks_too, &[BlinkLoop]), [Rest, Blink]);
    assert_eq!(of(&[], &[None]), [Rest]);
    assert_eq!(of(&[], &[BlinkLoop, WaveOnce]), [Rest]);
    assert_eq!(mount_frames_for(MASCOT_ANIMATIONS, &[None]), [Rest]);
    assert_eq!(
        mount_frames_for(MASCOT_ANIMATIONS, &[BlinkLoop, WaveOnce]),
        [Rest, Blink, Wave]
    );
}

#[test]
fn the_mascot_knows_what_its_package_says() {
    let contract =
        fs::read_to_string(Path::new(CRATE).join("assets/mascot/animations.json")).unwrap();
    let contract: Value = serde_json::from_str(&contract).unwrap();
    assert_eq!(MASCOT_ANIMATIONS.rest_frame, contract["restFrame"]);
    let names = [
        (OverseerSequence::None, "none"),
        (OverseerSequence::BlinkLoop, "blink-loop"),
        (OverseerSequence::WaveOnce, "wave-once"),
    ];
    for ((sequence, frames), (named, name)) in MASCOT_ANIMATIONS.sequences.iter().zip(names) {
        assert_eq!(*sequence, named);
        assert_eq!(
            json!(frames),
            contract["sequences"][name]["mountFrames"],
            "{name}"
        );
    }
    for frame in MascotFrame::ALL {
        assert!(
            contract["frames"][frame.key()].is_object(),
            "{}",
            frame.key()
        );
    }
}

/// The package is there only after `npm install`, so the digests of its files stand in for it.
const MASCOT_FILES: [(&str, &str); 5] = [
    (
        "animations.css",
        "a5ddd53e41158731377ada2cbbcbcd2a96fe9d3396687d3d8b10744b1ad13897",
    ),
    (
        "animations.json",
        "4c331a433dc2f19fce6b3e3f8c2c3fdc5f31fa4e02ef2f391a02fd56916d6d4d",
    ),
    (
        "overseer.svg",
        "cf1c04d2415e02e38649c9cf7c7376359579ec1c0ac52c6d421fd42997e07f78",
    ),
    (
        "overseer-blink.svg",
        "cab943616ee014a037217055eb77ef661c5dcf516fcaa6bcb95915fbb8c7a1e9",
    ),
    (
        "overseer-wave.svg",
        "f074fecc1d693d73c10be314129ded1aa35e279b43000b4620eb4d86ae8dbd20",
    ),
];

fn digest(path: &Path) -> io::Result<String> {
    let text = fs::read_to_string(path)?;
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let bytes = Sha256::digest(lines.join("\n"));
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[test]
fn the_mascot_is_the_package_one() {
    let package =
        Path::new(CRATE).join("../../../../node_modules/@kangentic/branding/assets/mascot");
    for (name, expected) in MASCOT_FILES {
        let ours = digest(&Path::new(CRATE).join("assets/mascot").join(name)).unwrap();
        assert_eq!(
            ours, expected,
            "{name} is not the one of @kangentic/branding"
        );
        if let Ok(theirs) = digest(&package.join(name)) {
            assert_eq!(theirs, expected, "{name} of @kangentic/branding changed");
        }
    }
}

#[test]
fn a_second_confirm_while_a_restart_is_on_its_way_asks_nothing() {
    let queue = Queue::default();
    let app = queue.app();
    let restart = LanguageRestart::new(app.app.clone());
    drop(restart.restart(Locale::De));
    drop(restart.restart(Locale::De));
    queue.run();
    assert_eq!(
        app.asked(),
        [json!(["language.setLanguageAndRestart", ["de"]])]
    );
}

#[test]
fn a_restart_that_fails_says_so_and_can_be_tried_again() {
    let queue = Queue::default();
    let app = queue.app();
    app.window
        .fail("language.setLanguageAndRestart", "the file is read only");
    let restart = LanguageRestart::new(app.app.clone());
    drop(restart.restart(Locale::De));
    queue.run();
    let toast = json!([
        "error",
        "Couldn't restart",
        null,
        "Restart Kangentic to apply the change."
    ]);
    assert_eq!(app.shown_toasts(), [toast]);
    app.asked();
    drop(restart.restart(Locale::De));
    assert_eq!(app.asked().len(), 1);
}
