//! The program a shim hands its script to, and the whole path of what a shim names through a variable.

use std::sync::LazyLock;

use super::batch_text::{last_command_words, unquoted};
use super::program_line::FULLY_QUALIFIED_WINDOWS_PATH;
use super::variables::{
    BATCH_SET, GENERATOR_VARIABLES, KnownVariables, batch_shim_folder_of, expanded_set_value,
};
use super::{BatchShimPs1Refusal, NpmShims, SHIM_FOLDER_ROOT, last_path_segment};
use crate::agent::lines_of;
use crate::js_regex::JsRegex;
use kangentic_shared_domain::js::{is_space, trim};

/// A program path rooted at the shim's folder, with its quotes off.
pub(super) static ROOTED_PROGRAM_PATH: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(&format!("^{SHIM_FOLDER_ROOT}(.+)$"), "i"));

/// The programs that can start a `.ps1` in a shim's place.
pub(super) const POWERSHELL_NAMES: &[&str] = &["pwsh", "powershell"];
/// The program that can start a script with no extension.
pub(super) const NODE_NAMES: &[&str] = &["node"];

/// A shim's text, and how its lines name the script they start.
pub(super) struct StartLines<'shim> {
    pub path: &'shim str,
    pub content: &'shim str,
    /// Matches the script as a quoted word.
    pub script: &'shim JsRegex,
    /// What the first group of `script` has to be, when `script` finds others too.
    pub relative_target: Option<&'shim str>,
}

/// A program with the flags a shim gives it.
pub(super) struct InterpreterStart {
    pub program: String,
    pub flags: Option<Vec<String>>,
}

/// A program a shim's line may start.
struct NamedProgram {
    /// Its file name in small letters, without `.exe`.
    name: String,
    place: ProgramPlace,
}

enum ProgramPlace {
    /// A bare name, which cmd looks for in `PATH`.
    Bare(String),
    Path(String),
    /// A path that cannot be known.
    Unknown,
}

impl NpmShims<'_> {
    /// `pathInFull(writtenPath, shimPath, environment)`: the path with its variables replaced as cmd replaces
    /// them. `None` when what cmd would start is not certain, or depends on the drive it stands on.
    pub(super) fn path_in_full(
        &self,
        written_path: &str,
        shim_path: &str,
        known: &KnownVariables<'_>,
    ) -> Option<String> {
        let full_path = if written_path.contains('%') {
            let shim_folder = batch_shim_folder_of(shim_path, self.platform);
            let lookup = |name: &str| {
                let value = known.value_of(name).filter(|value| !value.is_empty());
                value.map(str::to_owned)
            };
            // Why it cannot be expanded is not told apart here: the start is refused either way.
            let expanded = expanded_set_value(written_path, &shim_folder, lookup).ok()?;
            // cmd expands a value once, so a `%` that is left is part of no path.
            if expanded.contains(['%', '"']) {
                return None;
            }
            expanded
        } else {
            written_path.to_owned()
        };
        FULLY_QUALIFIED_WINDOWS_PATH
            .is_match(&full_path)
            .then_some(full_path)
    }

    /// `namedProgramOf(spelling, shimPath, fullPathOf)`
    fn named_program_of(
        &self,
        spelling: &str,
        shim_path: &str,
        full_path_of: impl FnOnce(&str) -> Option<String>,
    ) -> NamedProgram {
        static BARE_NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[\w.-]+$", ""));
        // First, because `%~dp0pwsh.exe` has no separator in front of the name.
        let beside_shim = ROOTED_PROGRAM_PATH.group(spelling, 1);
        let name = last_path_segment(beside_shim.unwrap_or(spelling)).to_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name).to_owned();
        let place = if BARE_NAME.is_match(spelling) {
            ProgramPlace::Bare(spelling.to_owned())
        } else {
            match beside_shim {
                Some(beside_shim) => self.under_shim_folder(shim_path, beside_shim),
                None => full_path_of(spelling),
            }
            .map_or(ProgramPlace::Unknown, ProgramPlace::Path)
        };
        NamedProgram { name, place }
    }

    /// `programsNamedBy(word, shim, variables, inherited)`: the programs the word may stand for, none for a
    /// variable with no value.
    fn programs_named_by(
        &self,
        word: &str,
        shim: &StartLines<'_>,
        known: &KnownVariables<'_>,
    ) -> Vec<NamedProgram> {
        static VARIABLE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^%(\w+)%$", ""));
        let as_written = |written: &str| {
            self.named_program_of(written, shim.path, |written_path| {
                self.path_in_full(written_path, shim.path, known)
            })
        };
        let spelling = unquoted(word);
        let Some(variable) = VARIABLE.group(spelling, 1) else {
            return vec![as_written(spelling)];
        };
        let value = known.value_of(variable).filter(|value| !value.is_empty());
        let Some(value) = value.filter(|_| known.is_complete()) else {
            // A generator sets its own in an `IF EXIST`, so each value it may have counts. So does each of
            // any name when one `SET` could not be followed.
            let small = variable.to_lowercase();
            if known.is_complete() && !GENERATOR_VARIABLES.contains(&small.as_str()) {
                return Vec::new();
            }
            let assignments = JsRegex::new(&format!(r#"{BATCH_SET}{variable}=([^"\r\n]*)"#), "gim");
            return assignments
                .captures_iter(shim.content)
                .filter_map(|found| found.get(1).map(|value| as_written(trim(value.as_str()))))
                .collect();
        };
        // cmd splits a value with a space where no quotes are around the word.
        let is_one_word = word.starts_with('"') || !value.contains(is_space);
        let shim_folder = batch_shim_folder_of(shim.path, self.platform);
        vec![self.named_program_of(value, shim.path, |value| {
            if !is_one_word || value.contains(['%', '"']) {
                return None;
            }
            if let Some(beside_shim) = value.strip_prefix(&shim_folder) {
                return self.under_shim_folder(shim.path, beside_shim);
            }
            FULLY_QUALIFIED_WINDOWS_PATH
                .is_match(value)
                .then(|| value.to_owned())
        })]
    }

    /// `interpreterLaunchOf(shim, programNames, fileExists, variables, inherited)`: the program of
    /// `program_names` that the shim hands its script to, read from the shim's own lines.
    pub(super) fn interpreter_start_of(
        &self,
        shim: &StartLines<'_>,
        program_names: &[&str],
        known: &KnownVariables<'_>,
    ) -> Result<InterpreterStart, BatchShimPs1Refusal> {
        // No `/`: Git Bash makes a Windows path of a word that begins with one.
        static PLAIN_FLAG: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[\w.:-]+$", ""));

        let mut program_name: Option<String> = None;
        let mut flags: Option<Vec<&str>> = None;
        let mut program_path: Option<String> = None;
        let mut bare_name: Option<String> = None;
        for line in lines_of(shim.content) {
            for found in shim.script.captures_iter(line) {
                let wanted = shim.relative_target.is_none_or(|target| {
                    found.get(1).is_some_and(|group| group.as_str() == target)
                });
                let Some(argument) = found.get(0).filter(|_| wanted) else {
                    continue;
                };
                let after_target = trim(&line[argument.end()..]);
                if !after_target.contains("%*") {
                    continue;
                }
                let before_target = &line[..argument.start()];
                if after_target != "%*" {
                    return Err(BatchShimPs1Refusal::AfterScript);
                }
                if before_target.matches('"').count() % 2 != 0 {
                    return Err(BatchShimPs1Refusal::InsideQuotes);
                }
                let mut line_flags = last_command_words(before_target);
                if line_flags.is_empty() {
                    return Err(BatchShimPs1Refusal::NoProgram);
                }
                let program_word = line_flags.remove(0);
                if !line_flags.iter().all(|flag| PLAIN_FLAG.is_match(flag)) {
                    return Err(BatchShimPs1Refusal::UnquotableFlag);
                }
                if flags.as_ref().is_some_and(|flags| *flags != line_flags) {
                    return Err(BatchShimPs1Refusal::TwoStarts);
                }
                flags = Some(line_flags);
                let program_word = program_word.strip_prefix('@').unwrap_or(program_word);
                let programs = self.programs_named_by(program_word, shim, known);
                if programs.is_empty() {
                    return Err(BatchShimPs1Refusal::UnsetVariable);
                }
                for named in programs {
                    if !program_names.contains(&named.name.as_str()) {
                        return Err(BatchShimPs1Refusal::OtherProgram);
                    }
                    if program_name
                        .as_ref()
                        .is_some_and(|name| *name != named.name)
                    {
                        return Err(BatchShimPs1Refusal::TwoStarts);
                    }
                    program_name = Some(named.name);
                    match named.place {
                        ProgramPlace::Bare(name) => bare_name = Some(name),
                        ProgramPlace::Unknown => {
                            return Err(BatchShimPs1Refusal::ProgramNotFullPath);
                        }
                        ProgramPlace::Path(path) => {
                            if program_path
                                .as_ref()
                                .is_some_and(|earlier| *earlier != path)
                            {
                                return Err(BatchShimPs1Refusal::TwoStarts);
                            }
                            program_path = Some(path);
                        }
                    }
                }
            }
        }
        let flags = flags.ok_or(BatchShimPs1Refusal::NoStartLine)?;
        let program = program_path
            .filter(|program| self.files.exists(program))
            .or(bare_name)
            .ok_or(BatchShimPs1Refusal::ProgramMissing)?;
        Ok(InterpreterStart {
            program,
            flags: (!flags.is_empty()).then(|| flags.into_iter().map(str::to_owned).collect()),
        })
    }
}
