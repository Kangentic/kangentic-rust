//! How a shim's program is started without the shim, or why it is not.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::batch_text::unquoted;
use super::interpreter::{
    InterpreterStart, NODE_NAMES, POWERSHELL_NAMES, ROOTED_PROGRAM_PATH, StartLines,
};
use super::program_line::{WrapperProgramLine, program_line_of, with_launcher_detail};
use super::variables::{
    CarriedVariables, ChainVariables, GENERATOR_VARIABLES, KnownVariables, RefusedVariable,
    ShimVariables, WRAPPER_GENERATOR_VARIABLES, carried_of, chain_variables_after,
};
use super::{
    BatchShimGiveUp, BatchShimGiveUpDetail, BatchShimLaunch, BatchShimPs1Refusal, BatchShimShape,
    BatchShimTargetKind, MAX_SHIM_HOPS, NpmShims, ROOTED_BATCH_ARGUMENT, TargetPresence,
    is_windows_batch_shim, parse_npm_shim_target,
};
use crate::Platform;
use crate::js_regex::{JsRegex, escape};
use crate::shared::child_env::Environment;

pub(super) type BatchShimOutcome = Result<BatchShimLaunch, BatchShimGiveUpDetail>;

static EXE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.exe$", "i"));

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

impl InterpreterStart {
    fn launch(self, script: &str, variables: ChainVariables) -> BatchShimLaunch {
        launch_with(self.program, self.flags, Some(script), variables)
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

type ShimOutcome<'shim> = Result<ShimVariables<'shim>, RefusedVariable>;

impl NpmShims<'_> {
    /// `expandedWrapperPath(writtenPath, shimPath, variables)`. After a `SET` that could not be carried, no
    /// variable is known, since it may be that one's.
    fn expanded_wrapper_path(
        &self,
        written_path: &str,
        shim_path: &str,
        variables: &ShimOutcome<'_>,
    ) -> Option<String> {
        match variables {
            Ok(variables) => self.path_in_full(written_path, shim_path, &variables.at_start),
            Err(_) if written_path.contains('%') => None,
            Err(_) => {
                let nothing = Environment::new();
                self.path_in_full(
                    written_path,
                    shim_path,
                    &KnownVariables::incomplete(&nothing),
                )
            }
        }
    }

    /// `wrapperNodeOf(word, shimPath, variables, fileExists)`
    fn wrapper_node_of(
        &self,
        word: &str,
        shim_path: &str,
        variables: &ShimOutcome<'_>,
    ) -> Option<String> {
        static BARE_NODE: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"^node(?:\.exe)?$", "i"));
        let spelling = unquoted(word.strip_prefix('@').unwrap_or(word));
        if BARE_NODE.is_match(spelling) {
            return Some("node".to_owned());
        }
        let node_path = if let Some(beside_shim) = ROOTED_PROGRAM_PATH.group(spelling, 1) {
            self.under_shim_folder(shim_path, beside_shim)?
        } else if spelling.contains('%') && !word.starts_with('"') {
            // With no quotes around it, a value with a space in it is two words to cmd.
            return None;
        } else {
            self.expanded_wrapper_path(spelling, shim_path, variables)?
        };
        let is_node = Platform::Windows.basename(&node_path).to_lowercase() == "node.exe";
        (is_node && self.files.exists(&node_path)).then_some(node_path)
    }

    /// `wrapperOutcome(shim, wrapper, chain, dependencies)`
    fn wrapper_outcome(
        &self,
        shim_path: &str,
        content: &str,
        wrapper: &WrapperProgramLine,
        read: &mut dyn FnMut(&str) -> Option<String>,
        environment: &Environment,
        chain: Chain,
    ) -> BatchShimOutcome {
        let shaped = |reason| BatchShimGiveUpDetail {
            shape: Some(wrapper.shape),
            ..gave_up(reason)
        };
        let written_target = wrapper.written_target.as_str();
        let variables = chain_variables_after(
            shim_path,
            content,
            self.platform,
            &chain.variables,
            WRAPPER_GENERATOR_VARIABLES,
            environment,
        );
        let Some(target) = self.expanded_wrapper_path(written_target, shim_path, &variables) else {
            return Err(match variables {
                Err(refused) => shaped(BatchShimGiveUp::OwnSetup).with_variable(refused),
                Ok(_) => shaped(BatchShimGiveUp::Unparsed),
            });
        };
        let target_kind = target_kind_of(&target);
        let present = self.files.exists(&target);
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

        if target_kind == BatchShimTargetKind::Ps1 {
            let variables = variables.map_err(|refused| {
                refuse(BatchShimGiveUp::TargetPs1)
                    .with_ps1(BatchShimPs1Refusal::OwnVariable)
                    .with_variable(refused)
            })?;
            let quoted_path = JsRegex::new(&format!("\"{}\"", escape(written_target)), "gi");
            let lines = StartLines {
                path: shim_path,
                content,
                script: &quoted_path,
                relative_target: None,
            };
            let power_shell = self
                .interpreter_start_of(&lines, POWERSHELL_NAMES, &variables.at_start)
                .map_err(|refused| refuse(BatchShimGiveUp::TargetPs1).with_ps1(refused))?;
            if chain.node_path_set {
                return Err(refuse(BatchShimGiveUp::NodePath));
            }
            if !wrapper.nothing_else_runs {
                return Err(refuse(BatchShimGiveUp::OwnSetup));
            }
            return Ok(power_shell.launch(&target, Ok(variables.carried)));
        }

        let quoted_target = format!("\"{written_target}\"");
        let (target_is_program, node) = match wrapper.command_words.as_slice() {
            [program] => (*program == quoted_target, None),
            [program, script] if *script == quoted_target => {
                (false, self.wrapper_node_of(program, shim_path, &variables))
            }
            _ => (false, None),
        };
        match target_kind {
            BatchShimTargetKind::Batch if !target_is_program || chain.hop >= MAX_SHIM_HOPS => {
                return Err(refuse(BatchShimGiveUp::TargetBatch));
            }
            BatchShimTargetKind::Other => return Err(refuse(BatchShimGiveUp::TargetOther)),
            BatchShimTargetKind::Extensionless if node.is_none() => {
                return Err(refuse(BatchShimGiveUp::TargetExtensionless));
            }
            _ => {}
        }
        let carried = variables
            .map_err(|refused| refuse(BatchShimGiveUp::OwnSetup).with_variable(refused))?
            .carried;
        if !wrapper.single_start || wrapper.text_after_arguments {
            return Err(refuse(BatchShimGiveUp::Unparsed));
        }
        if !wrapper.nothing_else_runs {
            return Err(refuse(BatchShimGiveUp::OwnSetup));
        }
        match (target_kind, node) {
            (BatchShimTargetKind::Batch, _) => {
                let next = Chain {
                    hop: chain.hop + 1,
                    node_path_set: chain.node_path_set,
                    variables: Ok(carried),
                };
                self.shim_chain_outcome(&target, read, environment, next)
            }
            (BatchShimTargetKind::Exe, _) if target_is_program => {
                Ok(launch_with(target, None, None, Ok(carried)))
            }
            (BatchShimTargetKind::Exe, _) | (_, None) => Err(refuse(BatchShimGiveUp::Unparsed)),
            (_, Some(_)) if chain.node_path_set => Err(refuse(BatchShimGiveUp::NodePath)),
            (_, Some(node)) => Ok(launch_with(node, None, Some(&target), Ok(carried))),
        }
    }

    /// `shimChainOutcome(shimPath, dependencies, chain)`. `read` gives a shim's text, or `None` when it
    /// cannot be read.
    pub(super) fn shim_chain_outcome(
        &self,
        shim_path: &str,
        read: &mut dyn FnMut(&str) -> Option<String>,
        environment: &Environment,
        chain: Chain,
    ) -> BatchShimOutcome {
        static PS1: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.ps1$", "i"));
        static NODE_SCRIPT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.[cm]?js$", "i"));

        let content = read(shim_path).ok_or_else(|| gave_up(BatchShimGiveUp::Unreadable))?;
        let node_path_set = chain.node_path_set || content.to_uppercase().contains("NODE_PATH");
        let relative_target = parse_npm_shim_target(&content);
        let target = relative_target
            .and_then(|target| Some((target, self.under_shim_folder(shim_path, target)?)));
        let Some((relative_target, target)) = target else {
            let (shape, wrapper) = program_line_of(&content);
            let Some(wrapper) = wrapper else {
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
                node_path_set,
                ..chain
            };
            return self.wrapper_outcome(shim_path, &content, &wrapper, read, environment, chain);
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
            return Ok(launch_with(target, None, None, carried_of(variables)));
        }
        if is_windows_batch_shim(&target) {
            if chain.hop >= MAX_SHIM_HOPS {
                return Err(gave_up(BatchShimGiveUp::TargetBatch));
            }
            let next = Chain {
                hop: chain.hop + 1,
                node_path_set,
                variables: carried_of(variables),
            };
            return self.shim_chain_outcome(&target, read, environment, next);
        }
        let lines = StartLines {
            path: shim_path,
            content: &content,
            script: &ROOTED_BATCH_ARGUMENT,
            relative_target: Some(relative_target),
        };
        if PS1.is_match(&target) {
            let variables = variables.map_err(|refused| {
                gave_up(BatchShimGiveUp::TargetPs1)
                    .with_ps1(BatchShimPs1Refusal::OwnVariable)
                    .with_variable(refused)
            })?;
            let power_shell = self
                .interpreter_start_of(&lines, POWERSHELL_NAMES, &variables.at_start)
                .map_err(|refused| gave_up(BatchShimGiveUp::TargetPs1).with_ps1(refused))?;
            return if node_path_set {
                Err(gave_up(BatchShimGiveUp::NodePath))
            } else {
                Ok(power_shell.launch(&target, Ok(variables.carried)))
            };
        }
        if self.platform.extname(&target).is_empty() {
            // Its name does not say what runs it. Only the shim's own line does.
            let inherited = KnownVariables::incomplete(environment);
            let known = variables.as_ref().map_or(&inherited, |own| &own.at_start);
            // Which word stopped it is not told: the refusal is the same for each.
            let node = self
                .interpreter_start_of(&lines, NODE_NAMES, known)
                .map_err(|_| gave_up(BatchShimGiveUp::TargetExtensionless))?;
            return if node_path_set {
                Err(gave_up(BatchShimGiveUp::NodePath))
            } else {
                Ok(node.launch(&target, carried_of(variables)))
            };
        }
        if !NODE_SCRIPT.is_match(&target) {
            return Err(gave_up(BatchShimGiveUp::TargetOther));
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
        Ok(launch_with(
            program,
            None,
            Some(&target),
            carried_of(variables),
        ))
    }

    /// `batchShimProgramsOf(shimPath, { environment })`: every file the shim leads to, there or not, and then
    /// the program the last one runs through.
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
        let mut variables: ChainVariables = Ok(CarriedVariables::default());
        let mut current = shim_path.to_owned();
        for _ in 0..MAX_SHIM_HOPS {
            let Some(content) = read(&current) else { break };
            let relative_target = parse_npm_shim_target(&content);
            let own = chain_variables_after(
                &current,
                &content,
                self.platform,
                &variables,
                if relative_target.is_none() {
                    WRAPPER_GENERATOR_VARIABLES
                } else {
                    GENERATOR_VARIABLES
                },
                environment,
            );
            let target = match relative_target {
                Some(relative_target) => self.under_shim_folder(&current, relative_target),
                None => program_line_of(&content).1.and_then(|wrapper| {
                    self.expanded_wrapper_path(&wrapper.written_target, &current, &own)
                }),
            };
            variables = carried_of(own);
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
        let outcome = self.shim_chain_outcome(shim_path, &mut read, environment, Chain::start());
        if let Ok(launch) = outcome
            && !programs.contains(&launch.program)
        {
            programs.push(launch.program);
        }
        programs
    }
}
