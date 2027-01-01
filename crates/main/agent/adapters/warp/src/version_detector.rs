//! `version-detector.ts`: finds Oz, which has a version command of its own.

use std::sync::{Arc, LazyLock};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, DetectionServices,
};
use kangentic_agent_common::agent::cli::exec_version::VersionLaunch;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::child_env::Environment;

use crate::Machine;

/// The version in what `oz dump-debug-info` prints.
#[must_use]
pub fn parse_warp_version(output: &str) -> Option<String> {
    static VERSION: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"Warp version:\s*Some\("([^"]+)"\)"#, ""));
    VERSION.group(output, 1).map(str::to_owned)
}

/// Warp's own script has a few lines.
const MAX_SHIM_BYTES: u64 = 64 * 1024;

/// A variable, whatever the case of its name, from the first that has it.
fn look_up<'a>(name: &str, sources: [&'a Environment; 2]) -> Option<&'a str> {
    let wanted = name.to_lowercase();
    let mut variables = sources.into_iter().flatten();
    variables
        .find(|(key, _)| key.to_lowercase() == wanted)
        .map(|(_, value)| value.as_str())
}

/// The program that Warp's `oz.cmd` runs, with the variables it sets. `None` when it runs none, or one whose path is not
/// whole. The script is only on Windows, so its paths are read as those of Windows everywhere.
#[must_use]
pub fn parse_warp_cli_shim(
    text: &str,
    shim_folder: &str,
    environment: &Environment,
) -> Option<VersionLaunch> {
    static LINE_END: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\r?\n", ""));
    static SET: LazyLock<JsRegex> = LazyLock::new(|| {
        let name = "([A-Za-z_][A-Za-z0-9_]*)";
        JsRegex::new(
            &format!(r#"^\s*set\s+(?:"{name}=([^"]*)"|{name}=([^"]*?))\s*$"#),
            "i",
        )
    });
    static RUN: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"^\s*"([^"]+\.exe)"\s+%\*\s*$"#, "i"));
    static VARIABLE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new("%([A-Za-z_][A-Za-z0-9_]*)%", "g"));
    static OWN_FOLDER: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("%~dp0", "gi"));

    let mut env = Environment::default();
    let mut file = None;
    for line in LINE_END.split(text) {
        if let Some(set) = SET.captures(line) {
            let either = |quoted, bare| {
                set.get(quoted)
                    .or(set.get(bare))
                    .map_or("", |part| part.as_str())
            };
            env.insert(either(1, 3).to_owned(), either(2, 4).to_owned());
        } else if file.is_none()
            && let Some(program) = RUN.group(line, 1)
        {
            let program = VARIABLE.replace_all_with(program, |reference| {
                let whole = reference.get(0).map_or("", |part| part.as_str());
                let name = reference.get(1).map_or("", |part| part.as_str());
                look_up(name, [&env, environment])
                    .unwrap_or(whole)
                    .to_owned()
            });
            let separator = if shim_folder.ends_with(['\\', '/']) {
                ""
            } else {
                "\\"
            };
            let folder = format!("{shim_folder}{separator}");
            file = Some(OWN_FOLDER.replace_all_with(&program, |_| folder.clone()));
        }
    }
    let file = Platform::Windows.normalize(&file?);
    let is_whole = !file.contains('%') && Platform::Windows.is_absolute(&file);
    is_whole.then_some(VersionLaunch { file, env })
}

/// The program to ask for the version in place of the path that was found. Run through `cmd`, as every other CLI is
/// asked on Windows, `oz.cmd` prints nothing: its `warp.exe` has no console. `None` asks the path as it is.
#[must_use]
pub fn warp_version_launch(machine: &Machine, path: &str) -> Option<VersionLaunch> {
    if !machine.platform.is_windows() {
        return None;
    }
    let extension = Platform::Windows.extname(path).to_lowercase();
    if extension == ".exe" {
        return Some(VersionLaunch {
            file: path.to_owned(),
            env: Environment::from_iter([("WARP_CLI_MODE".to_owned(), "1".to_owned())]),
        });
    }
    let disk = &*machine.disk;
    let is_shim = extension == ".cmd" || extension == ".bat";
    if !is_shim || disk.stat(path).ok()?.size > MAX_SHIM_BYTES {
        return None;
    }
    let text = disk.read_text(path).ok()?;
    let folder = Platform::Windows.dirname(path);
    parse_warp_cli_shim(&text, &folder, &(machine.environment)())
        .filter(|launch| disk.exists(&launch.file))
}

#[must_use]
pub fn warp_detector(machine: &Machine, services: Arc<DetectionServices>) -> AgentDetector {
    let mut config = AgentDetectorConfig::new("oz", Arc::new(parse_warp_version));
    config.version_args = Some(vec!["dump-debug-info".to_owned()]);
    let machine = machine.clone();
    config.version_launch = Some(Arc::new(move |path| warp_version_launch(&machine, path)));
    config.supports_wsl_cli = true;
    AgentDetector::new(config, services)
}
