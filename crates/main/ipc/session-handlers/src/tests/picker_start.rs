//! The folder in which a folder picker opens, against `fixtures/record/picker-start.ts`.

use kangentic_agent_common::Platform;
use serde_json::Value;

use super::cases;
use crate::system::picker_start_folder::resolve_picker_start_folder;

#[test]
fn opens_the_picker_in_a_folder_that_exists() {
    for (system, platform) in [("windows", Platform::Windows), ("linux", Platform::Linux)] {
        for case in cases(&format!("picker-start-{system}")) {
            let requested = case.raw_argument(0).and_then(Value::as_str);
            let there: Vec<String> = case.argument(2);
            let exists = |path: &str| there.iter().any(|known| known == path);
            let home: String = case.argument(1);
            case.assert_returns(&resolve_picker_start_folder(
                platform, requested, &home, exists,
            ));
        }
    }
}
