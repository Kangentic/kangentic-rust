//! `fixtures/record/browser-payload.ts`

use indexmap::IndexMap;
use serde_json::{Value, json};

use crate::browser::browser_payload::{
    AnnotationsPayloadPaths, build_annotations_payload, build_prompt_payload, describe_drawing,
    format_ancestors, format_styles, is_cross_drive_path, is_meaningful_style, is_trivial_wrapper,
    is_valid_session_id, png_width, read_capture_input, valid_annotation_inputs,
};
use crate::tests::cases;

#[test]
fn a_page_with_annotations_reads_the_same() {
    for case in cases("annotation-payloads") {
        let input = read_capture_input(case.argument(0)).unwrap();
        let captures: Vec<(String, String)> = case.argument(1);
        let paths = AnnotationsPayloadPaths {
            screenshot: r".kangentic\sessions\s\captures\capture-1.png".to_owned(),
            captures: captures.into_iter().collect(),
            details: r".kangentic\sessions\s/captures/annotations-1.xml".to_owned(),
        };
        let built = build_annotations_payload(&input, &paths);
        case.assert_returns(&json!({ "payload": built.payload, "detailsXml": built.details_xml }));
    }
}

#[test]
fn a_page_without_annotations_reads_the_same() {
    for case in cases("prompt-payloads") {
        let input = read_capture_input(case.argument(0)).unwrap();
        case.assert_returns(&build_prompt_payload(&input, &case.argument::<String>(1)));
    }
}

#[test]
fn a_malformed_annotation_is_left_out() {
    for case in cases("annotation-inputs") {
        let valid = valid_annotation_inputs(&case.argument::<Value>(0)).into_iter();
        let facts = valid.map(|one| json!([one.number, one.capture_id, one.items.len()]));
        case.assert_returns(&facts.collect::<Vec<_>>());
    }
}

#[test]
fn an_element_is_told_in_the_same_words() {
    for case in cases("payload-styles") {
        let styles: IndexMap<String, String> = case.argument(0);
        let each: Vec<bool> = styles
            .iter()
            .map(|(key, value)| is_meaningful_style(key, value))
            .collect();
        let mut formatted = format_styles(&styles);
        if formatted.is_empty() {
            formatted.push("(defaults)".to_owned());
        }
        case.assert_returns(&json!([formatted, each]));
    }
    for case in cases("payload-ancestors") {
        case.assert_returns(&format_ancestors(&case.argument::<Vec<_>>(0)));
    }
    for case in cases("trivial-wrappers") {
        case.assert_returns(&is_trivial_wrapper(&case.argument::<String>(0)));
    }
}

#[test]
fn what_goes_into_a_path_is_checked_the_same() {
    for case in cases("payload-paths") {
        let value: String = case.argument(0);
        case.assert_returns(&(is_valid_session_id(&value), is_cross_drive_path(&value)));
    }
}

#[test]
fn a_drawing_and_a_picture_measure_the_same() {
    for case in cases("drawings") {
        case.assert_returns(&describe_drawing(&case.argument::<Vec<_>>(0)));
    }
    for case in cases("png-widths") {
        case.assert_returns(&png_width(&case.argument::<String>(0)));
    }
}
