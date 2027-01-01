//! `npm-shim-target.ts`: what a CLI's batch shim starts.
//!
//! Package managers put a `.cmd` beside each CLI on Windows. cmd changes a long prompt on its way through
//! one, so the app reads the shim and starts its program itself. A shim it cannot read for certain is given
//! up on, with a reason.

use std::collections::HashMap;
use std::io;
use std::sync::LazyLock;

use serde::Serialize;

use crate::Platform;
use crate::files::{Files, is_not_a_directory, is_not_found};
use crate::js_regex::JsRegex;
use crate::shared::child_env::{Environment, child_process_env};
use kangentic_shared_types::text_enum;

mod batch_text;
mod launch;
mod program_line;
mod variables;

use launch::{BatchShimOutcome, Chain};

/// The folder of the shim itself, for a pattern.
const SHIM_FOLDER_ROOT: &str = r"(?:%dp0%|%~dp0)[\\/]?";
static ROOTED_BATCH_ARGUMENT: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(&format!("\"{SHIM_FOLDER_ROOT}([^\"]+)\""), "gi"));

const MAX_SHIM_FILE_BYTES: u64 = 64 * 1024;

/// How many shims in a row are read.
pub const MAX_SHIM_HOPS: usize = 3;

/// `isWindowsBatchShim(agentPath)`
#[must_use]
pub fn is_windows_batch_shim(agent_path: &str) -> bool {
    static BATCH: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.(cmd|bat)$", "i"));
    BATCH.is_match(agent_path)
}

/// `isNpmShimCandidate(candidatePath)`
#[must_use]
pub fn is_npm_shim_candidate(candidate_path: &str) -> bool {
    static CANDIDATE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.(cmd|bat|ps1)$", "i"));
    CANDIDATE.is_match(candidate_path)
}

fn last_path_segment(candidate_path: &str) -> &str {
    candidate_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(candidate_path)
}

/// `parseNpmShimTarget(content)`: what the shim starts, as written, from the shim's own folder.
#[must_use]
pub fn parse_npm_shim_target(content: &str) -> Option<&str> {
    static ROOTED_SHELL_ARGUMENT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#""\$basedir(?:_win)?\/([^"]+)""#, "g"));
    let is_script = |argument: &&str| {
        let name = last_path_segment(argument).to_lowercase();
        !matches!(name.as_str(), "node" | "node.exe" | "node$exe")
    };
    let last_in = |pattern: &JsRegex| {
        pattern
            .captures_iter(content)
            .filter_map(|found| found.get(1).map(|argument| argument.as_str()))
            .filter(is_script)
            .last()
    };
    last_in(&ROOTED_SHELL_ARGUMENT).or_else(|| last_in(&ROOTED_BATCH_ARGUMENT))
}

/// How to start a shim's program without the shim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchShimLaunch {
    pub program: String,
    /// What the program gets before the script.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_arguments: Option<Vec<String>>,
    /// What the program runs, or `None` when it is the CLI itself.
    pub script: Option<String>,
    /// What the shim sets first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<Environment>,
    /// What the shim takes out of the environment first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unset: Option<Vec<String>>,
}

text_enum! {
    /// Why a shim is not started directly.
    pub enum BatchShimGiveUp {
        Unreadable = "unreadable",
        Unparsed = "unparsed",
        TargetMissing = "target_missing",
        TargetBatch = "target_batch",
        TargetPs1 = "target_ps1",
        TargetExtensionless = "target_extensionless",
        TargetOther = "target_other",
        NodePath = "node_path",
        OwnSetup = "own_setup",
    }
}

text_enum! {
    /// What kind of file a wrapper starts.
    pub enum BatchShimTargetKind {
        Exe = "exe",
        ScriptJs = "script_js",
        Ps1 = "ps1",
        Batch = "batch",
        Extensionless = "extensionless",
        Other = "other",
    }
}

text_enum! {
    /// How a batch file that is no npm shim names its program.
    pub enum BatchShimShape {
        AbsolutePath = "absolute_path",
        EnvVarPath = "env_var_path",
        UnquotedShimFolder = "unquoted_shim_folder",
        UnquotedProgram = "unquoted_program",
        CallsBatch = "calls_batch",
        NoProgramLine = "no_program_line",
        Other = "other",
    }
}

text_enum! {
    /// How a launcher that never passes `%*` on reads its arguments.
    pub enum BatchShimArguments {
        ShiftLoop = "shift_loop",
        Numbered = "numbered",
        None = "none",
    }
}

text_enum! {
    /// What such a launcher starts. The first of these that it starts is the one named.
    pub enum BatchShimStarts {
        Powershell = "powershell",
        Node = "node",
        Exe = "exe",
        Other = "other",
        None = "none",
    }
}

text_enum! {
    /// How many lines such a launcher has.
    pub enum BatchShimLineCount {
        Zero = "0",
        UnderTen = "1-9",
        UnderFifty = "10-49",
        FiftyOrMore = "50+",
    }
}

text_enum! {
    /// Why a shim that hands a script to PowerShell is not started directly.
    pub enum BatchShimPs1Refusal {
        OwnVariable = "own_variable",
        NoStartLine = "no_start_line",
        AfterScript = "after_script",
        InsideQuotes = "inside_quotes",
        NoProgram = "no_program",
        UnquotableFlag = "unquotable_flag",
        UnsetVariable = "unset_variable",
        OtherProgram = "other_program",
        ProgramNotFullPath = "program_not_full_path",
        TwoStarts = "two_starts",
        ProgramMissing = "program_missing",
    }
}

text_enum! {
    /// Why a variable the shim sets cannot be carried.
    pub enum BatchShimVariableShape {
        Conditional = "conditional",
        Switch = "switch",
        DelayedExpansion = "delayed_expansion",
        UnresolvedReference = "unresolved_reference",
        CaretOrQuote = "caret_or_quote",
        Pipe = "pipe",
        ParenCut = "paren_cut",
        Redirect = "redirect",
        OddName = "odd_name",
        EmptyValue = "empty_value",
        EmbeddedSet = "embedded_set",
        Dp0Reassigned = "dp0_reassigned",
        Other = "other",
    }
}

text_enum! {
    /// Which variable that is, with nothing the user wrote in it.
    pub enum BatchShimVariableName {
        Path = "path",
        Other = "other",
    }
}

text_enum! {
    /// Whether a wrapper's target is on disk.
    pub enum TargetPresence {
        Present = "present",
        Missing = "missing",
    }
}

/// Why a shim is not started directly, with what is known about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchShimGiveUpDetail {
    pub gave_up: BatchShimGiveUp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ps1: Option<BatchShimPs1Refusal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<BatchShimShape>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<TargetPresence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<BatchShimTargetKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable: Option<BatchShimVariableShape>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable_name: Option<BatchShimVariableName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launcher_arguments: Option<BatchShimArguments>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launcher_starts: Option<BatchShimStarts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launcher_lines: Option<BatchShimLineCount>,
}

impl BatchShimGiveUpDetail {
    const fn of(gave_up: BatchShimGiveUp) -> Self {
        Self {
            gave_up,
            ps1: None,
            shape: None,
            target: None,
            target_kind: None,
            variable: None,
            variable_name: None,
            launcher_arguments: None,
            launcher_starts: None,
            launcher_lines: None,
        }
    }
}

text_enum! {
    /// What the program behind a shim looks like on disk.
    pub enum ShimProgramState {
        Whole = "whole",
        NotAProgram = "not_a_program",
        Missing = "missing",
        Unreadable = "unreadable",
        /// Gone, and an updater's `<name>.old.<number>` is there.
        SetAside = "set_aside",
        Unknown = "unknown",
    }
}

/// `batchShimShapeOf(content)`
#[must_use]
pub fn batch_shim_shape_of(content: &str) -> BatchShimShape {
    program_line::program_line_of(content).0
}

/// `batchShimEnvironmentOf(adapterEnv)`: the environment a shim is read against.
#[must_use]
pub fn batch_shim_environment_of(adapter_env: Option<&Environment>) -> Environment {
    let overrides = adapter_env.into_iter().flatten();
    child_process_env(overrides.map(|(key, value)| (key.as_str(), Some(value.as_str()))))
}

/// Reads shims from the disk. `environment` is what a shim's `%NAME%` stands for: `process.env` in the
/// original where a caller gives none.
#[derive(Clone, Copy)]
pub struct NpmShims<'files> {
    files: &'files dyn Files,
    platform: Platform,
}

impl<'files> NpmShims<'files> {
    #[must_use]
    pub const fn new(files: &'files dyn Files, platform: Platform) -> Self {
        Self { files, platform }
    }

    /// `readShimFromDisk(candidatePath)`. `None` for a file that is not there or too large to be a shim.
    fn read_shim(&self, candidate_path: &str) -> Option<String> {
        let stat = self.files.stat(candidate_path).ok()?;
        if stat.size > MAX_SHIM_FILE_BYTES {
            return None;
        }
        self.files.read_text(candidate_path).ok()
    }

    /// `underShimFolder(shimPath, relativePath)`
    fn under_shim_folder(&self, shim_path: &str, relative_path: &str) -> Option<String> {
        let segments = relative_path
            .split(['\\', '/'])
            .filter(|segment| !segment.is_empty());
        let folder = self.platform.dirname(shim_path);
        let parts: Vec<&str> = std::iter::once(folder.as_str()).chain(segments).collect();
        (parts.len() > 1).then(|| self.platform.join(&parts))
    }

    /// `npmShimTargetPath(shimPath)`: the whole path of what the shim starts.
    #[must_use]
    pub fn npm_shim_target_path(&self, shim_path: &str) -> Option<String> {
        let content = self.read_shim(shim_path)?;
        self.under_shim_folder(shim_path, parse_npm_shim_target(&content)?)
    }

    /// `missingNpmShimTarget(shimPath)`: that path, when nothing is there.
    #[must_use]
    pub fn missing_npm_shim_target(&self, shim_path: &str) -> Option<String> {
        self.npm_shim_target_path(shim_path)
            .filter(|target| !self.files.exists(target))
    }

    /// `isWindowsCliProgramWhole(cliPath)`: whether the CLI's program is there and no half-written file. One
    /// that cannot be judged counts as whole.
    #[must_use]
    pub fn is_windows_cli_program_whole(&self, cli_path: &str) -> bool {
        if self.is_missing(cli_path) {
            return false;
        }
        let program_path = if is_npm_shim_candidate(cli_path) {
            self.npm_shim_target_path(cli_path)
        } else {
            Some(cli_path.to_owned())
        };
        program_path.is_none_or(|program_path| {
            matches!(
                self.program_file_state_of(&program_path),
                ShimProgramState::Whole | ShimProgramState::Unreadable
            )
        })
    }

    /// `programFileStateOf(programPath)`
    fn program_file_state_of(&self, program_path: &str) -> ShimProgramState {
        static EXE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.exe$", "i"));
        /// The first bytes of every Windows program.
        const WINDOWS_PROGRAM_MAGIC: &[u8] = b"MZ";
        if self.is_missing(program_path) {
            return ShimProgramState::Missing;
        }
        if !EXE.is_match(program_path) {
            return ShimProgramState::Whole;
        }
        match self
            .files
            .read_start(program_path, WINDOWS_PROGRAM_MAGIC.len())
        {
            Ok(head) if head == WINDOWS_PROGRAM_MAGIC => ShimProgramState::Whole,
            Ok(_) => ShimProgramState::NotAProgram,
            Err(error) if is_not_found(&error) => ShimProgramState::Missing,
            Err(_) => ShimProgramState::Unreadable,
        }
    }

    /// `shimProgramStateOf(shimPath)`
    #[must_use]
    pub fn shim_program_state_of(&self, shim_path: &str) -> ShimProgramState {
        let Some(program_path) = self.npm_shim_target_path(shim_path) else {
            return ShimProgramState::Unknown;
        };
        match self.program_file_state_of(&program_path) {
            ShimProgramState::Missing if self.has_set_aside_copy(&program_path) => {
                ShimProgramState::SetAside
            }
            state => state,
        }
    }

    /// `hasSetAsideCopy(programPath)`
    fn has_set_aside_copy(&self, program_path: &str) -> bool {
        let prefix = format!("{}.old.", self.platform.basename(program_path)).to_lowercase();
        self.files
            .names_in(&self.platform.dirname(program_path))
            .unwrap_or_default()
            .iter()
            .any(|name| name.to_lowercase().starts_with(&prefix))
    }

    /// `isMissing(candidatePath)`: only when the disk says so. Any other failure counts as there.
    fn is_missing(&self, candidate_path: &str) -> bool {
        let says_missing = |error: io::Error| is_not_found(&error) || is_not_a_directory(&error);
        self.files
            .link_stat(candidate_path)
            .is_err_and(says_missing)
    }

    fn batch_shim_launch_outcome(
        &self,
        shim_path: &str,
        environment: &Environment,
    ) -> BatchShimOutcome {
        self.shim_chain_outcome(
            shim_path,
            &mut |path| self.read_shim(path),
            environment,
            &Chain::start(),
        )
    }

    /// `directLaunchOfBatchShim(shimPath, { environment })`: `None` when the shim has to run itself.
    #[must_use]
    pub fn direct_launch_of_batch_shim(
        &self,
        shim_path: &str,
        environment: &Environment,
    ) -> Option<BatchShimLaunch> {
        self.batch_shim_launch_outcome(shim_path, environment).ok()
    }

    /// `batchShimGiveUpOf(shimPath, { environment })`
    #[must_use]
    pub fn batch_shim_give_up_of(
        &self,
        shim_path: &str,
        environment: &Environment,
    ) -> Option<BatchShimGiveUp> {
        self.batch_shim_give_up_detail_of(shim_path, environment)
            .map(|detail| detail.gave_up)
    }

    /// `batchShimGiveUpDetailOf(shimPath, { environment })`
    #[must_use]
    pub fn batch_shim_give_up_detail_of(
        &self,
        shim_path: &str,
        environment: &Environment,
    ) -> Option<BatchShimGiveUpDetail> {
        self.batch_shim_launch_outcome(shim_path, environment).err()
    }

    /// `batchShimProgramsOf(shimPath, { environment })`: every file the shim leads to, there or not.
    #[must_use]
    pub fn batch_shim_programs_of(
        &self,
        shim_path: &str,
        environment: &Environment,
    ) -> Vec<String> {
        let mut contents: HashMap<String, String> = HashMap::new();
        let mut read = |path: &str| {
            if let Some(content) = contents.get(path) {
                return Some(content.clone());
            }
            let content = self.read_shim(path)?;
            contents.insert(path.to_owned(), content.clone());
            Some(content)
        };
        let mut programs: Vec<String> = Vec::new();
        let mut current = shim_path.to_owned();
        for _ in 0..MAX_SHIM_HOPS {
            let Some(content) = read(&current) else { break };
            let target = match parse_npm_shim_target(&content) {
                Some(relative_target) => self.under_shim_folder(&current, relative_target),
                None => program_line::program_line_of(&content)
                    .1
                    .map(|absolute| absolute.target),
            };
            let Some(target) = target else { break };
            if target.contains('%') || programs.contains(&target) {
                break;
            }
            programs.push(target.clone());
            if !is_windows_batch_shim(&target) {
                break;
            }
            current = target;
        }
        let outcome = self.shim_chain_outcome(shim_path, &mut read, environment, &Chain::start());
        if let Ok(launch) = outcome
            && !programs.contains(&launch.program)
        {
            programs.push(launch.program);
        }
        programs
    }
}

#[cfg(test)]
mod tests;
