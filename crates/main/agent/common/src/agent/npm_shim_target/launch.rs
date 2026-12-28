//! How a shim's program is started without the shim, or why it is not.

use std::sync::LazyLock;

use super::batch_text::{last_command_words, unquoted};
use super::program_line::{
    AbsoluteProgramLine, FULLY_QUALIFIED_WINDOWS_PATH, program_line_of, with_launcher_detail,
};
use super::variables::{
    BATCH_SET, CarriedVariables, ChainVariables, GENERATOR_VARIABLES, RefusedVariable,
    WRAPPER_GENERATOR_VARIABLES, chain_variables_after,
};
use super::{
    BatchShimGiveUp, BatchShimGiveUpDetail, BatchShimLaunch, BatchShimPs1Refusal, BatchShimShape,
    BatchShimTargetKind, MAX_SHIM_HOPS, NpmShims, ROOTED_BATCH_ARGUMENT, SHIM_FOLDER_ROOT,
    TargetPresence, is_windows_batch_shim, last_path_segment, parse_npm_shim_target,
};
use crate::Platform;
use crate::agent::lines_of;
use crate::js_regex::{JsRegex, escape};
use crate::shared::child_env::Environment;
use kangentic_shared_domain::js::trim;

pub(super) type BatchShimOutcome = Result<BatchShimLaunch, BatchShimGiveUpDetail>;

static EXE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.exe$", "i"));
static ROOTED_PROGRAM_PATH: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(&format!("^{SHIM_FOLDER_ROOT}(.+)$"), "i"));

/// Where in a chain of shims this one is.
pub(super) struct Chain {
    pub hop: usize,
    pub node_path_set: bool,
    pub variables: ChainVariables,
}

impl Chain {
    pub fn start() -> Self {
        Self {
            hop: 1,
            node_path_set: false,
            variables: Ok(CarriedVariables::default()),
        }
    }
}

fn gave_up(reason: BatchShimGiveUp) -> BatchShimGiveUpDetail {
    BatchShimGiveUpDetail::of(reason)
}

impl BatchShimGiveUpDetail {
    /// `variableDetailOf(variables)`, on this refusal.
    fn with_variable(self, refused: RefusedVariable) -> Self {
        Self {
            variable: Some(refused.shape),
            variable_name: Some(refused.name),
            ..self
        }
    }

    fn with_ps1(self, refused: BatchShimPs1Refusal) -> Self {
        Self {
            ps1: Some(refused),
            ..self
        }
    }
}

/// A start with what the chain carries: `launchVariablesOf(variables)`.
fn launch_with(
    program: String,
    program_arguments: Option<Vec<String>>,
    script: Option<&str>,
    variables: ChainVariables,
) -> BatchShimLaunch {
    let CarriedVariables { environment, unset } = variables.unwrap_or_default();
    BatchShimLaunch {
        program,
        program_arguments,
        script: script.map(str::to_owned),
        environment: (!environment.is_empty()).then_some(environment),
        unset: (!unset.is_empty()).then(|| unset.into_values().collect()),
    }
}

/// `targetKindOf(target)`
fn target_kind_of(target: &str) -> BatchShimTargetKind {
    match Platform::Windows.extname(target).to_lowercase().as_str() {
        ".exe" => BatchShimTargetKind::Exe,
        ".js" | ".mjs" | ".cjs" => BatchShimTargetKind::ScriptJs,
        ".ps1" => BatchShimTargetKind::Ps1,
        ".cmd" | ".bat" => BatchShimTargetKind::Batch,
        "" => BatchShimTargetKind::Extensionless,
        _ => BatchShimTargetKind::Other,
    }
}

/// `programSpellings(word, content)`: the word, or every value the shim gives the variable it names.
fn program_spellings(word: &str, content: &str) -> Vec<String> {
    static VARIABLE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^%(\w+)%$", ""));
    let spelling = unquoted(word);
    let Some(variable) = VARIABLE.group(spelling, 1) else {
        return vec![spelling.to_owned()];
    };
    let assignments = JsRegex::new(&format!(r#"{BATCH_SET}{variable}=([^"\r\n]*)"#), "gim");
    assignments
        .captures_iter(content)
        .filter_map(|found| found.get(1).map(|value| trim(value.as_str()).to_owned()))
        .collect()
}

/// `programPathInFull(spelling, environment)`
fn program_path_in_full(spelling: &str, environment: &Environment) -> Option<String> {
    static REFERENCE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("%([^%]+)%", "g"));
    let mut every_name_set = true;
    let expanded = REFERENCE.replace_all_with(spelling, |reference| {
        let wanted = reference
            .get(1)
            .map_or("", |name| name.as_str())
            .to_lowercase();
        let entry = environment
            .iter()
            .find(|(key, _)| key.to_lowercase() == wanted);
        every_name_set &= entry.is_some();
        entry.map(|(_, value)| value.clone()).unwrap_or_default()
    });
    (every_name_set && FULLY_QUALIFIED_WINDOWS_PATH.is_match(&expanded)).then_some(expanded)
}

/// A PowerShell and the flags it gets.
struct PowerShellStart {
    program: String,
    flags: Vec<String>,
}

impl PowerShellStart {
    fn launch(self, script: &str, variables: ChainVariables) -> BatchShimLaunch {
        let flags = (!self.flags.is_empty()).then_some(self.flags);
        launch_with(self.program, flags, Some(script), variables)
    }
}

impl NpmShims<'_> {
    /// `wrapperNodeOf(word, shimPath, fileExists)`
    fn wrapper_node_of(&self, word: &str, shim_path: &str) -> Option<String> {
        static BARE_NODE: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"^node(?:\.exe)?$", "i"));
        let spelling = unquoted(word.strip_prefix('@').unwrap_or(word));
        if BARE_NODE.is_match(spelling) {
            return Some("node".to_owned());
        }
        let node_path = self.named_node_path_of(spelling, shim_path)?;
        let is_node = Platform::Windows.basename(&node_path).to_lowercase() == "node.exe";
        (is_node && self.files.exists(&node_path)).then_some(node_path)
    }

    /// `namedNodePathOf(spelling, shimPath)`
    fn named_node_path_of(&self, spelling: &str, shim_path: &str) -> Option<String> {
        if let Some(beside_shim) = ROOTED_PROGRAM_PATH.group(spelling, 1) {
            return self.under_shim_folder(shim_path, beside_shim);
        }
        let in_full = !spelling.contains('%') && FULLY_QUALIFIED_WINDOWS_PATH.is_match(spelling);
        in_full.then(|| spelling.to_owned())
    }

    /// `absoluteWrapperOutcome(shim, wrapper, chain, fileExists, environment)`
    fn absolute_wrapper_outcome(
        &self,
        shim_path: &str,
        content: &str,
        wrapper: &AbsoluteProgramLine,
        chain: &Chain,
        environment: &Environment,
    ) -> BatchShimOutcome {
        let shaped = |reason| BatchShimGiveUpDetail {
            shape: Some(BatchShimShape::AbsolutePath),
            ..gave_up(reason)
        };
        let target = wrapper.target.as_str();
        if target.contains('%') {
            return Err(shaped(BatchShimGiveUp::Unparsed));
        }
        let target_kind = target_kind_of(target);
        let present = self.files.exists(target);
        let refuse = |reason| BatchShimGiveUpDetail {
            target: Some(if present {
                TargetPresence::Present
            } else {
                TargetPresence::Missing
            }),
            target_kind: Some(target_kind),
            ..shaped(reason)
        };
        if !present {
            return Err(refuse(BatchShimGiveUp::TargetMissing));
        }
        let variables = chain_variables_after(
            shim_path,
            content,
            self.platform,
            &chain.variables,
            WRAPPER_GENERATOR_VARIABLES,
            environment,
        );
        match target_kind {
            BatchShimTargetKind::Ps1 => {
                if let Err(refused) = variables {
                    return Err(refuse(BatchShimGiveUp::TargetPs1)
                        .with_ps1(BatchShimPs1Refusal::OwnVariable)
                        .with_variable(refused));
                }
                let quoted_path = JsRegex::new(&format!("\"{}\"", escape(target)), "gi");
                let power_shell = self
                    .power_shell_launch_of(shim_path, content, &quoted_path, None, environment)
                    .map_err(|refused| refuse(BatchShimGiveUp::TargetPs1).with_ps1(refused))?;
                if chain.node_path_set {
                    return Err(refuse(BatchShimGiveUp::NodePath));
                }
                if !wrapper.nothing_else_runs {
                    return Err(refuse(BatchShimGiveUp::OwnSetup));
                }
                return Ok(power_shell.launch(target, variables));
            }
            BatchShimTargetKind::Batch => return Err(refuse(BatchShimGiveUp::TargetBatch)),
            BatchShimTargetKind::Extensionless => {
                return Err(refuse(BatchShimGiveUp::TargetExtensionless));
            }
            BatchShimTargetKind::Other => return Err(refuse(BatchShimGiveUp::TargetOther)),
            BatchShimTargetKind::Exe | BatchShimTargetKind::ScriptJs => {}
        }
        if let Err(refused) = variables {
            return Err(refuse(BatchShimGiveUp::OwnSetup).with_variable(refused));
        }
        if !wrapper.single_start || wrapper.text_after_arguments {
            return Err(refuse(BatchShimGiveUp::Unparsed));
        }
        if !wrapper.nothing_else_runs {
            return Err(refuse(BatchShimGiveUp::OwnSetup));
        }
        let quoted_target = format!("\"{target}\"");
        let node = match (target_kind, wrapper.command_words.as_slice()) {
            (BatchShimTargetKind::Exe, [program]) if *program == quoted_target => {
                return Ok(launch_with(target.to_owned(), None, None, variables));
            }
            (BatchShimTargetKind::ScriptJs, [program, script]) if *script == quoted_target => {
                self.wrapper_node_of(program, shim_path)
            }
            _ => None,
        };
        match node {
            None => Err(refuse(BatchShimGiveUp::Unparsed)),
            Some(_) if chain.node_path_set => Err(refuse(BatchShimGiveUp::NodePath)),
            Some(node) => Ok(launch_with(node, None, Some(target), variables)),
        }
    }

    /// `powerShellLaunchOf(shim, fileExists, environment)`: the PowerShell the shim hands its script to. The
    /// script is what `script` matches, with `relative_target` as its first group when that is given.
    fn power_shell_launch_of(
        &self,
        shim_path: &str,
        content: &str,
        script: &JsRegex,
        relative_target: Option<&str>,
        environment: &Environment,
    ) -> Result<PowerShellStart, BatchShimPs1Refusal> {
        static PLAIN_FLAG: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[\w.:-]+$", ""));
        static BARE_NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[\w.-]+$", ""));

        let mut power_shell_name: Option<String> = None;
        let mut flags: Option<Vec<&str>> = None;
        let mut program_path: Option<String> = None;
        let mut bare_name: Option<String> = None;
        for line in lines_of(content) {
            for found in script.captures_iter(line) {
                let wanted = relative_target.is_none_or(|target| {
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
                let spellings = program_spellings(program_word, content);
                if spellings.is_empty() {
                    return Err(BatchShimPs1Refusal::UnsetVariable);
                }
                for spelling in spellings {
                    let beside_shim = ROOTED_PROGRAM_PATH.group(&spelling, 1);
                    let name = last_path_segment(beside_shim.unwrap_or(&spelling)).to_lowercase();
                    let name = name.strip_suffix(".exe").unwrap_or(&name);
                    if name != "pwsh" && name != "powershell" {
                        return Err(BatchShimPs1Refusal::OtherProgram);
                    }
                    if power_shell_name
                        .as_ref()
                        .is_some_and(|earlier| earlier != name)
                    {
                        return Err(BatchShimPs1Refusal::TwoStarts);
                    }
                    power_shell_name = Some(name.to_owned());
                    if BARE_NAME.is_match(&spelling) {
                        bare_name = Some(spelling);
                        continue;
                    }
                    let named_path = match beside_shim {
                        Some(beside_shim) => self.under_shim_folder(shim_path, beside_shim),
                        None => program_path_in_full(&spelling, environment),
                    };
                    let named_path = named_path.ok_or(BatchShimPs1Refusal::ProgramNotFullPath)?;
                    if program_path
                        .as_ref()
                        .is_some_and(|earlier| *earlier != named_path)
                    {
                        return Err(BatchShimPs1Refusal::TwoStarts);
                    }
                    program_path = Some(named_path);
                }
            }
        }
        let flags = flags.ok_or(BatchShimPs1Refusal::NoStartLine)?;
        let program = program_path
            .filter(|program| self.files.exists(program))
            .or(bare_name)
            .ok_or(BatchShimPs1Refusal::ProgramMissing)?;
        Ok(PowerShellStart {
            program,
            flags: flags.into_iter().map(str::to_owned).collect(),
        })
    }

    /// `shimChainOutcome(shimPath, dependencies, chain)`. `read` gives a shim's text, or `None` when it
    /// cannot be read.
    pub(super) fn shim_chain_outcome(
        &self,
        shim_path: &str,
        read: &mut dyn FnMut(&str) -> Option<String>,
        environment: &Environment,
        chain: &Chain,
    ) -> BatchShimOutcome {
        static PS1: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.ps1$", "i"));
        static NODE_SCRIPT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.[cm]?js$", "i"));

        let content = read(shim_path).ok_or_else(|| gave_up(BatchShimGiveUp::Unreadable))?;
        let node_path_set = chain.node_path_set || content.to_uppercase().contains("NODE_PATH");
        let relative_target = parse_npm_shim_target(&content);
        let target = relative_target
            .and_then(|target| Some((target, self.under_shim_folder(shim_path, target)?)));
        let Some((relative_target, target)) = target else {
            let (shape, absolute) = program_line_of(&content);
            let Some(absolute) = absolute else {
                let detail = BatchShimGiveUpDetail {
                    shape: Some(shape),
                    ..gave_up(BatchShimGiveUp::Unparsed)
                };
                return Err(if shape == BatchShimShape::NoProgramLine {
                    with_launcher_detail(&content, detail)
                } else {
                    detail
                });
            };
            let chain = Chain {
                hop: chain.hop,
                node_path_set,
                variables: chain.variables.clone(),
            };
            return self.absolute_wrapper_outcome(
                shim_path,
                &content,
                &absolute,
                &chain,
                environment,
            );
        };
        let variables = chain_variables_after(
            shim_path,
            &content,
            self.platform,
            &chain.variables,
            GENERATOR_VARIABLES,
            environment,
        );
        if !self.files.exists(&target) {
            return Err(gave_up(BatchShimGiveUp::TargetMissing));
        }
        if EXE.is_match(&target) {
            return Ok(launch_with(target, None, None, variables));
        }
        if is_windows_batch_shim(&target) {
            if chain.hop >= MAX_SHIM_HOPS {
                return Err(gave_up(BatchShimGiveUp::TargetBatch));
            }
            let next = Chain {
                hop: chain.hop + 1,
                node_path_set,
                variables,
            };
            return self.shim_chain_outcome(&target, read, environment, &next);
        }
        if PS1.is_match(&target) {
            if let Err(refused) = variables {
                return Err(gave_up(BatchShimGiveUp::TargetPs1)
                    .with_ps1(BatchShimPs1Refusal::OwnVariable)
                    .with_variable(refused));
            }
            let power_shell = self
                .power_shell_launch_of(
                    shim_path,
                    &content,
                    &ROOTED_BATCH_ARGUMENT,
                    Some(relative_target),
                    environment,
                )
                .map_err(|refused| gave_up(BatchShimGiveUp::TargetPs1).with_ps1(refused))?;
            return if node_path_set {
                Err(gave_up(BatchShimGiveUp::NodePath))
            } else {
                Ok(power_shell.launch(&target, variables))
            };
        }
        if !NODE_SCRIPT.is_match(&target) {
            return Err(gave_up(if self.platform.extname(&target).is_empty() {
                BatchShimGiveUp::TargetExtensionless
            } else {
                BatchShimGiveUp::TargetOther
            }));
        }
        if node_path_set {
            return Err(gave_up(BatchShimGiveUp::NodePath));
        }
        let sibling_node = self
            .platform
            .join(&[&self.platform.dirname(shim_path), "node.exe"]);
        let program = if self.files.exists(&sibling_node) {
            sibling_node
        } else {
            "node".to_owned()
        };
        Ok(launch_with(program, None, Some(&target), variables))
    }
}
