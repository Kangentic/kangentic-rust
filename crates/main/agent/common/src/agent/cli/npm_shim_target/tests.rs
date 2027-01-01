use std::collections::BTreeMap;

use super::*;
use crate::files::MemoryFiles;

const SHIM: &str = r"C:\shims\testcli.cmd";
const PROGRAM: &str = r"C:\shims\pkg\bin\testcli.exe";

fn reads_as_recorded(fixture: &str, platform: Platform) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let shim: String = case.argument(0);
        let files = MemoryFiles::new(&case.argument::<BTreeMap<String, String>>(1));
        let environment: Environment = case.argument(2);
        let shims = NpmShims::new(&files, platform);
        case.assert_returns(&(
            shims.direct_launch_of_batch_shim(&shim, &environment),
            shims.batch_shim_give_up_detail_of(&shim, &environment),
            shims.batch_shim_programs_of(&shim, &environment),
            shims.npm_shim_target_path(&shim),
            shims.missing_npm_shim_target(&shim),
        ));
    }
}

#[test]
fn reads_every_kind_of_shim_as_the_original() {
    reads_as_recorded("npm-shims", Platform::Windows);
}

#[test]
fn starts_a_script_with_no_extension_through_node_only_when_the_shim_does() {
    reads_as_recorded("newer/npm-shims-without-extension", Platform::Windows);
}

#[test]
fn finds_what_a_shim_names_through_a_variable_as_cmd_does() {
    reads_as_recorded("newer/npm-shims-variables", Platform::Windows);
    reads_as_recorded("newer/npm-shims-variables-mixed", Platform::Windows);
}

#[test]
fn reads_shims_mixed_from_every_piece_as_the_original() {
    reads_as_recorded("npm-shims-mixed", Platform::Windows);
}

#[test]
fn reads_a_shim_off_windows_as_the_original() {
    reads_as_recorded("npm-shims-linux", Platform::Linux);
}

#[test]
fn knows_a_shim_by_its_name() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "npm-shim-names") {
        let name: String = case.argument(0);
        case.assert_returns(&(is_windows_batch_shim(&name), is_npm_shim_candidate(&name)));
    }
}

#[test]
fn finds_the_target_and_the_shape_as_the_original() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "npm-shim-parse") {
        let content: String = case.argument(0);
        case.assert_returns(&(
            parse_npm_shim_target(&content),
            batch_shim_shape_of(&content),
        ));
    }
}

// The cases below are those of `npm-shim-program-state.test.ts`.

fn disk(target: &str, others: &[(&str, &str)]) -> MemoryFiles {
    let shim = format!("@ECHO off\r\n\"%dp0%\\{target}\"   %*\r\n");
    let files = others
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()));
    MemoryFiles::new(&files.chain([(SHIM.to_owned(), shim)]).collect())
}

fn state_of(files: &MemoryFiles) -> (bool, ShimProgramState) {
    let shims = NpmShims::new(files, Platform::Windows);
    (
        shims.is_windows_cli_program_whole(SHIM),
        shims.shim_program_state_of(SHIM),
    )
}

#[test]
fn counts_a_program_it_cannot_open_as_whole() {
    let files = disk(r"pkg\bin\testcli.exe", &[(PROGRAM, "MZ and more")]);
    assert_eq!(state_of(&files), (true, ShimProgramState::Whole));
    files.refuse_to_read(PROGRAM);
    assert_eq!(state_of(&files), (true, ShimProgramState::Unreadable));
    assert!(NpmShims::new(&files, Platform::Windows).is_windows_cli_program_whole(PROGRAM));
}

#[test]
fn tells_a_half_written_program_from_a_whole_one() {
    let files = disk(r"pkg\bin\testcli.exe", &[(PROGRAM, "M")]);
    assert_eq!(state_of(&files), (false, ShimProgramState::NotAProgram));
}

#[test]
fn does_not_judge_a_program_that_is_no_exe() {
    let files = disk(
        r"pkg\bin\testcli.js",
        &[(r"C:\shims\pkg\bin\testcli.js", "#!/usr/bin/env node\n")],
    );
    assert_eq!(state_of(&files), (true, ShimProgramState::Whole));
    let files = MemoryFiles::new(&BTreeMap::from([(
        SHIM.to_owned(),
        "echo 1.2.3\r\n".to_owned(),
    )]));
    assert_eq!(state_of(&files), (true, ShimProgramState::Unknown));
    files.remove_file(SHIM).unwrap();
    assert_eq!(state_of(&files), (false, ShimProgramState::Unknown));
}

#[test]
fn finds_the_copy_an_updater_set_aside() {
    let target = r"pkg\bin\testcli.exe";
    let beside = |name: &str| format!(r"C:\shims\pkg\bin\{name}");
    for name in [
        "testcli.exe.old.17",
        "TESTCLI.EXE.OLD.17",
        "TestCli.Exe.Old.17",
    ] {
        let files = disk(target, &[(&beside(name), "MZ")]);
        assert_eq!(state_of(&files), (false, ShimProgramState::SetAside));
    }
    let files = disk(target, &[(&beside("other.exe.old.1"), "MZ")]);
    assert_eq!(state_of(&files), (false, ShimProgramState::Missing));
    assert_eq!(
        state_of(&disk(target, &[])),
        (false, ShimProgramState::Missing)
    );
}

#[test]
fn does_not_read_a_file_too_large_to_be_a_shim() {
    let target = r"pkg\bin\testcli.exe";
    let files = disk(target, &[(PROGRAM, "MZ")]);
    let mut shim = files.read(SHIM).unwrap();
    shim.resize(64 * 1024, b'\n');
    files.write(SHIM, &shim).unwrap();
    assert_eq!(state_of(&files).1, ShimProgramState::Whole);
    shim.push(b'\n');
    files.write(SHIM, &shim).unwrap();
    assert_eq!(state_of(&files), (true, ShimProgramState::Unknown));
    let given_up =
        NpmShims::new(&files, Platform::Windows).batch_shim_give_up_of(SHIM, &Environment::new());
    assert_eq!(given_up, Some(BatchShimGiveUp::Unreadable));
}
