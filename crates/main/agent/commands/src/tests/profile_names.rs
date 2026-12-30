//! A profile as it is named elsewhere in the app, with the original `findProfile`.

use kangentic_shared_types::BoardProfile;
use serde_json::json;

use crate::find_profile;

#[test]
fn a_profile_is_found_by_its_id_or_by_its_name_whatever_the_case() {
    let profiles: Vec<BoardProfile> = serde_json::from_value(json!([
        { "id": "p1", "name": "Heavy", "columns": {} },
        { "id": "p2", "name": "Light é", "columns": {} },
    ]))
    .unwrap();
    let found = |selector| find_profile(&profiles, selector).map(|profile| profile.id.as_str());
    assert_eq!(found("p2"), Some("p2"));
    assert_eq!(found("heavy"), Some("p1"));
    assert_eq!(found("LIGHT É"), Some("p2"));
    assert_eq!(found("nobody"), None);
}
