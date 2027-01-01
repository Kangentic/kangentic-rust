//! The variables a shim sets before it starts its program, which a direct start has to carry.

use std::sync::LazyLock;

use indexmap::IndexMap;

use super::batch_text::{
    BatchCommand, COMMENT_LINE, Separator, batch_commands_of, batch_lines_of, program_lines_of,
};
use super::{BatchShimVariableName, BatchShimVariableShape};
use crate::Platform;
use crate::js_regex::JsRegex;
use crate::shared::child_env::Environment;
use kangentic_shared_domain::js::trim_start;

/// Names the generators of shims set for themselves, in small letters.
pub(super) const GENERATOR_VARIABLES: &[&str] = &[
    "dp0",
    "_prog",
    "pathext",
    "node_path",
    "_pnpm_codepage",
    "_pnpm_exit_code",
];
pub(super) const WRAPPER_GENERATOR_VARIABLES: &[&str] = &["dp0", "node_path"];
/// Names the shell itself needs.
const SHELL_VARIABLES: &[&str] = &["path", "systemroot", "comspec", "windir"];

/// A `SET` and the start of its name, for a pattern.
pub(super) const BATCH_SET: &str = r#"(?:^|[\s&|(@])SET\s+(?:\/[AP]\s+)?"?"#;

/// What the shims so far set, and which names they took away.
#[derive(Debug, Clone, Default)]
pub(super) struct CarriedVariables {
    pub environment: Environment,
    /// By name in small letters, as the environment spells it.
    pub unset: IndexMap<String, String>,
}

/// What the variables hold when a line of a shim begins. cmd expands a whole line before it runs any of it, so
/// a `SET` earlier on the same line does not count.
pub(super) struct KnownVariables<'shim> {
    inherited: &'shim Environment,
    carried: CarriedVariables,
    /// What these hold is not known, so they have no value here.
    generator_variables: &'shim [&'shim str],
    complete: bool,
}

impl<'shim> KnownVariables<'shim> {
    /// After a `SET` that could not be carried. Each of the shim's own variables may be that one's.
    pub fn incomplete(inherited: &'shim Environment) -> Self {
        Self {
            inherited,
            carried: CarriedVariables::default(),
            generator_variables: &[],
            complete: false,
        }
    }

    pub const fn is_complete(&self) -> bool {
        self.complete
    }

    /// `entryIgnoringCase(environmentUnder(inherited, carried, generatorVariables), name)`
    pub fn value_of(&self, name: &str) -> Option<&str> {
        if is_one_of(self.generator_variables, name)
            || self.carried.unset.contains_key(&name.to_lowercase())
        {
            return None;
        }
        entry_ignoring_case(&self.carried.environment, name)
            .or_else(|| entry_ignoring_case(self.inherited, name))
            .map(|(_, value)| value.as_str())
    }
}

/// What the start of a shim's program carries, and what a variable on its start line holds.
pub(super) struct ShimVariables<'shim> {
    pub carried: CarriedVariables,
    pub at_start: KnownVariables<'shim>,
}

/// The part that the next shim of a chain inherits.
pub(super) fn carried_of(variables: Result<ShimVariables<'_>, RefusedVariable>) -> ChainVariables {
    variables.map(|variables| variables.carried)
}

/// A variable a direct start cannot carry.
#[derive(Debug, Clone, Copy)]
pub(super) struct RefusedVariable {
    pub shape: BatchShimVariableShape,
    pub name: BatchShimVariableName,
}

pub(super) type ChainVariables = Result<CarriedVariables, RefusedVariable>;

fn refused<T>(shape: BatchShimVariableShape, variable: &str) -> Result<T, RefusedVariable> {
    Err(RefusedVariable {
        shape,
        name: variable_name_of(variable),
    })
}

/// `variableNameOf(name)`
fn variable_name_of(name: &str) -> BatchShimVariableName {
    if name.to_uppercase() == "PATH" {
        BatchShimVariableName::Path
    } else {
        BatchShimVariableName::Other
    }
}

/// `entryIgnoringCase(environment, name)`
fn entry_ignoring_case<'environment>(
    environment: &'environment Environment,
    name: &str,
) -> Option<(&'environment String, &'environment String)> {
    let wanted = name.to_lowercase();
    environment
        .iter()
        .find(|(key, _)| key.to_lowercase() == wanted)
}

/// `expandedSetValue(value, shimFolder, lookup)`
pub(super) fn expanded_set_value(
    value: &str,
    shim_folder: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<String, BatchShimVariableShape> {
    static NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[^\s%:~*\d][^%:]*$", ""));
    if value.contains('!') {
        return Err(BatchShimVariableShape::DelayedExpansion);
    }
    if value.contains(['^', '"']) {
        return Err(BatchShimVariableShape::CaretOrQuote);
    }
    let mut expanded = String::new();
    let mut rest = value;
    while let Some((plain, after_percent)) = rest.split_once('%') {
        expanded.push_str(plain);
        let folder = after_percent
            .get(..4)
            .is_some_and(|start| start.eq_ignore_ascii_case("~dp0"));
        if let Some(after) = after_percent.strip_prefix('%') {
            expanded.push('%');
            rest = after;
        } else if folder {
            expanded.push_str(shim_folder);
            rest = &after_percent[4..];
        } else {
            let (name, after) = after_percent.split_once('%').unwrap_or_default();
            if !NAME.is_match(name) {
                return Err(BatchShimVariableShape::UnresolvedReference);
            }
            if name.to_lowercase() == "dp0" {
                expanded.push_str(shim_folder);
            } else {
                expanded
                    .push_str(&lookup(name).ok_or(BatchShimVariableShape::UnresolvedReference)?);
            }
            rest = after;
        }
    }
    expanded.push_str(rest);
    Ok(expanded)
}

/// What a `SET` command assigns.
struct SetAssignment<'command> {
    name: &'command str,
    value: &'command str,
    /// `/a` or `/p`
    switched: bool,
    quoted_value: bool,
}

/// `setCommandOf(command)`
fn set_command_of(command: &str) -> Option<SetAssignment<'_>> {
    static SWITCH: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\/\w*\s*", ""));
    let rest = trim_start(command.get(3..)?);
    let switched = rest.starts_with('/');
    let assignment = match SWITCH.group(rest, 0) {
        Some(switch) => &rest[switch.len()..],
        None => rest,
    };
    if let Some(inner) = assignment.strip_prefix('"') {
        let equals = inner.find('=').filter(|equals| *equals > 0)?;
        // A text with no closing quote has the opening one as its value, as in the original.
        let value = match assignment.rfind('"') {
            Some(closing) if closing > 0 => assignment.get(equals + 2..closing).unwrap_or_default(),
            _ => "\"",
        };
        return Some(SetAssignment {
            name: &inner[..equals],
            value,
            switched,
            quoted_value: true,
        });
    }
    let (name, value) = assignment
        .split_once('=')
        .filter(|(name, _)| !name.is_empty())?;
    Some(SetAssignment {
        name,
        value,
        switched,
        quoted_value: false,
    })
}

/// `ownEmbeddedSetOf(text, generatorVariables)`: the name a `SET` further into a command sets.
fn own_embedded_set_of<'text>(
    text: &'text str,
    generator_variables: &[&str],
) -> Option<&'text str> {
    static EMBEDDED_BATCH_SET: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#"\sSET\s+(?:\/[AP]\s*)?"?([^=\s"]+)="#, "gi"));
    first_own_name(&EMBEDDED_BATCH_SET, text, generator_variables)
}

fn first_own_name<'text>(
    pattern: &JsRegex,
    text: &'text str,
    generator_variables: &[&str],
) -> Option<&'text str> {
    pattern
        .captures_iter(text)
        .filter_map(|found| found.get(1).map(|name| name.as_str()))
        .find(|name| !is_one_of(generator_variables, name))
}

fn is_one_of(names: &[&str], name: &str) -> bool {
    names.contains(&name.to_lowercase().as_str())
}

/// `refusalOfSet(assignment, command, runsConditionally)`
fn refusal_of_set(
    assignment: &SetAssignment<'_>,
    command: &BatchCommand<'_>,
    runs_conditionally: bool,
) -> Option<BatchShimVariableShape> {
    static ODD_NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r#"[\s%!^"]"#, ""));
    if runs_conditionally
        || command.depth > 0
        || matches!(command.after, Separator::AndAnd | Separator::OrOr)
    {
        return Some(BatchShimVariableShape::Conditional);
    }
    if assignment.switched {
        return Some(BatchShimVariableShape::Switch);
    }
    if command.after == Separator::Pipe
        || matches!(command.before, Separator::Pipe | Separator::OrOr)
    {
        return Some(BatchShimVariableShape::Pipe);
    }
    if ODD_NAME.is_match(assignment.name) {
        return Some(BatchShimVariableShape::OddName);
    }
    if !assignment.quoted_value {
        if matches!(command.before, Separator::Open | Separator::Close) {
            return Some(BatchShimVariableShape::ParenCut);
        }
        if assignment.value.contains(['<', '>']) {
            return Some(BatchShimVariableShape::Redirect);
        }
    }
    let empties_shell = assignment.value.is_empty() && is_one_of(SHELL_VARIABLES, assignment.name);
    empties_shell.then_some(BatchShimVariableShape::EmptyValue)
}

/// `batchShimFolderOf(shimPath)`: what `%~dp0` stands for in the shim.
pub(super) fn batch_shim_folder_of(shim_path: &str, platform: Platform) -> String {
    let folder = platform.normalize(&platform.dirname(shim_path));
    let separator = platform.separator();
    if folder.ends_with(separator) {
        folder
    } else {
        folder + separator
    }
}

/// `chainVariablesAfter(shim, before, generatorVariables, inherited)`: what the start of this shim's program
/// carries, after the shims before it.
pub(super) fn chain_variables_after<'shim>(
    shim_path: &str,
    content: &str,
    platform: Platform,
    before: &ChainVariables,
    generator_variables: &'shim [&'shim str],
    inherited: &'shim Environment,
) -> Result<ShimVariables<'shim>, RefusedVariable> {
    let mut reading = Reading {
        carried: before.clone()?,
        setlocal_stack: Vec::new(),
        jumped: false,
        depth: 0,
        shim_folder: batch_shim_folder_of(shim_path, platform),
        generator_variables,
        inherited,
        at_start: None,
    };
    let lines: Vec<String> = batch_lines_of(content)
        .iter()
        .map(|line| trim_start(line).to_owned())
        .collect();
    let program_line = program_lines_of(&lines).pop();
    let before_program = program_line.map_or(lines.len(), |program| program.index);
    for line in &lines[..before_program] {
        reading.read_line(line, line, false)?;
    }
    if let Some(program) = program_line {
        reading.read_line(program.line, program.around_arguments().0, true)?;
        if reading.jumped {
            reading.refuse_a_set_after_the_start(&lines[program.index + 1..])?;
        }
    }
    let at_start = reading.at_start.take();
    Ok(ShimVariables {
        at_start: at_start.unwrap_or_else(|| reading.known_now()),
        carried: reading.carried,
    })
}

struct Reading<'shim> {
    carried: CarriedVariables,
    setlocal_stack: Vec<CarriedVariables>,
    /// Whether the shim has jumped, so what follows may not run.
    jumped: bool,
    depth: usize,
    shim_folder: String,
    generator_variables: &'shim [&'shim str],
    inherited: &'shim Environment,
    /// What is known when the start line begins.
    at_start: Option<KnownVariables<'shim>>,
}

impl<'shim> Reading<'shim> {
    fn known_now(&self) -> KnownVariables<'shim> {
        KnownVariables {
            inherited: self.inherited,
            carried: self.carried.clone(),
            generator_variables: self.generator_variables,
            complete: true,
        }
    }

    fn is_generator_variable(&self, name: &str) -> bool {
        is_one_of(self.generator_variables, name)
    }

    /// Reads one line, of which `text` counts. The last command of the program line is the program itself.
    fn read_line(
        &mut self,
        line: &str,
        text: &str,
        is_program_line: bool,
    ) -> Result<(), RefusedVariable> {
        static LABEL: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^@?\s*:[^\s:]", ""));
        if COMMENT_LINE.is_match(line) {
            return Ok(());
        }
        if LABEL.is_match(line) {
            self.jumped = true;
            return Ok(());
        }
        let (mut commands, depth) = batch_commands_of(text, self.depth);
        self.depth = depth;
        if is_program_line {
            commands.pop();
        }
        let at_line_start = self.known_now();
        let mut line_conditional = false;
        for command in &commands {
            if self
                .read_command(command, &at_line_start, &mut line_conditional)?
                .is_break()
            {
                break;
            }
        }
        if is_program_line {
            self.at_start = Some(at_line_start);
        }
        Ok(())
    }

    /// Breaks at a comment, which cmd reads no further than.
    fn read_command(
        &mut self,
        command: &BatchCommand<'_>,
        at_line_start: &KnownVariables<'_>,
        line_conditional: &mut bool,
    ) -> Result<std::ops::ControlFlow<()>, RefusedVariable> {
        use std::ops::ControlFlow::{Break, Continue};
        static QUIET: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^@+\s*", ""));
        static JUMPS: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"\s(?:goto|exit|call\s+:)", "i"));
        static CALLS_LABEL: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^call\s+:", "i"));
        static SETS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r#"^set(?:\s|\/|")"#, "i"));

        let text = QUIET.replace(trim_start(command.text), "");
        let word = text
            .split(kangentic_shared_domain::js::is_space)
            .next()
            .unwrap_or_default();
        let word = word.to_lowercase();
        if word == "rem" || text.starts_with("::") {
            return Ok(Break(()));
        }
        match word.as_str() {
            "if" | "for" | "else" => {
                *line_conditional = true;
                if JUMPS.is_match(&text) {
                    self.jumped = true;
                }
                return match own_embedded_set_of(&text, self.generator_variables) {
                    Some(embedded) => refused(BatchShimVariableShape::Conditional, embedded),
                    None => Ok(Continue(())),
                };
            }
            "setlocal" => {
                self.setlocal_stack.push(self.carried.clone());
                return Ok(Continue(()));
            }
            "endlocal" => {
                if let Some(restored) = self.setlocal_stack.pop() {
                    self.carried = restored;
                }
                return Ok(Continue(()));
            }
            _ => {}
        }
        if word == "goto" || word == "exit" || CALLS_LABEL.is_match(&text) {
            self.jumped = true;
            return Ok(Continue(()));
        }
        let runs_conditionally = *line_conditional || self.jumped;
        if !SETS.is_match(&text) {
            return match own_embedded_set_of(&text, self.generator_variables) {
                Some(embedded) if runs_conditionally || command.depth > 0 => {
                    refused(BatchShimVariableShape::Conditional, embedded)
                }
                Some(embedded) => refused(BatchShimVariableShape::EmbeddedSet, embedded),
                None => Ok(Continue(())),
            };
        }
        if let Some(assignment) = set_command_of(&text) {
            self.assign(&assignment, command, runs_conditionally, at_line_start)?;
        }
        Ok(Continue(()))
    }

    fn assign(
        &mut self,
        assignment: &SetAssignment<'_>,
        command: &BatchCommand<'_>,
        runs_conditionally: bool,
        at_line_start: &KnownVariables<'_>,
    ) -> Result<(), RefusedVariable> {
        let name = assignment.name;
        if self.is_generator_variable(name) {
            if name.to_lowercase() == "dp0" && assignment.value.to_lowercase() != "%~dp0" {
                return Err(RefusedVariable {
                    shape: BatchShimVariableShape::Dp0Reassigned,
                    name: BatchShimVariableName::Other,
                });
            }
            return Ok(());
        }
        if let Some(refusal) = refusal_of_set(assignment, command, runs_conditionally) {
            return refused(refusal, name);
        }
        let key = name.to_lowercase();
        let previous =
            entry_ignoring_case(&self.carried.environment, name).map(|(key, _)| key.clone());
        let inherited_spelling =
            entry_ignoring_case(self.inherited, name).map(|(key, _)| key.clone());
        if assignment.value.is_empty() {
            if let Some(previous) = previous {
                self.carried.environment.shift_remove(&previous);
            }
            let spelling = inherited_spelling.unwrap_or_else(|| name.to_owned());
            self.carried.unset.insert(key, spelling);
            return Ok(());
        }
        let lookup = |wanted: &str| at_line_start.value_of(wanted).map(str::to_owned);
        let expanded = match expanded_set_value(assignment.value, &self.shim_folder, lookup) {
            Ok(expanded) => expanded,
            Err(shape) => return refused(shape, name),
        };
        if let Some(previous) = &previous {
            self.carried.environment.shift_remove(previous);
        }
        self.carried.unset.shift_remove(&key);
        let spelling = inherited_spelling
            .or(previous)
            .unwrap_or_else(|| name.to_owned());
        self.carried.environment.insert(spelling, expanded);
        Ok(())
    }

    /// Once a shim jumps, a `SET` below the start may have run before it.
    fn refuse_a_set_after_the_start(&self, lines: &[String]) -> Result<(), RefusedVariable> {
        static ANY_BATCH_SET: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(&format!(r#"{BATCH_SET}([^=\s"]+)="#), "gim"));
        let after_start: Vec<&str> = lines
            .iter()
            .map(String::as_str)
            .filter(|line| !COMMENT_LINE.is_match(line))
            .collect();
        match first_own_name(
            &ANY_BATCH_SET,
            &after_start.join("\n"),
            self.generator_variables,
        ) {
            Some(name) => refused(BatchShimVariableShape::Conditional, name),
            None => Ok(()),
        }
    }
}
