//! Who draws a design, and what each agent is told about it.
//!
//! The texts are read by agents, so they stay English.

use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

/// What the agent that calls a tool has to do with designs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignRole {
    /// The Design agent of a task.
    Drawer,
    /// The task's own agent, where a Design agent is set.
    TaskAgent,
    /// A session with no task of its own, where a Design agent is set.
    Outside,
    /// No Design agent is set, so whoever is asked draws.
    Unset,
}

/// What decides a caller's [`DesignRole`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignCaller {
    pub is_design_agent: bool,
    pub design_agent_set: bool,
    pub has_own_task: bool,
}

#[must_use]
pub const fn design_role_of(caller: DesignCaller) -> DesignRole {
    match caller {
        DesignCaller {
            is_design_agent: true,
            ..
        } => DesignRole::Drawer,
        DesignCaller {
            design_agent_set: false,
            ..
        } => DesignRole::Unset,
        DesignCaller {
            has_own_task: true, ..
        } => DesignRole::TaskAgent,
        _ => DesignRole::Outside,
    }
}

/// Whether the caller hands a design to another agent.
#[must_use]
pub const fn routes_designs(role: Option<DesignRole>) -> bool {
    matches!(role, Some(DesignRole::TaskAgent | DesignRole::Outside))
}

// A constant cannot be put into `concat!`, so the pieces that other texts repeat are macros.
macro_rules! pieces {
    ($($name:ident = $text:expr;)*) => { $(macro_rules! $name { () => { $text } })* };
}

pieces! {
    design_send = r#"kangentic_send_session_message with agent: "design""#;
    task_agent_send_call = r#"kangentic_send_session_message with agent: "task""#;
    task_agent_send = concat!(task_agent_send_call!(), " and that task's taskId");
    notes_tool = "kangentic_artifact_notes";
    relay_owner_notes = concat!("Relay the owner's pick or notes on a saved version with ", notes_tool!(), ".");
    sketch_is_a_design = "A sketch, wireframe or side-by-side of options the owner will pick from is a design too, even a rough one: send it, never draw it in your reply.";
    save_own_work = "Save your own work as one of the task's artifacts, where the owner sees it in the task's Artifacts view: a report, a PDF, a screenshot, a document, or an HTML page that shows what you did. It stays in the project, off the web.";
    save_path_shapes = "path is an .html file (saved as a page), one file of any other type (a picture, PDF, video, Markdown or other text, a Word, Excel or PowerPoint file, shown as it is), or a folder holding an index.html. A page is refused every fetch and connection to another origin, so inline its styles, scripts and images, or keep them in the folder.";
    save_versions = "Omit artifactId for a new artifact (name it); pass it to save the next version. This tool publishes nothing. Put a page on the web only when the owner asks for that.";
    read_lead = "Find one version of a local artifact: the folder its files are in where you run, and for a canvas the boards its canvas.json lists. Read it to learn what was drawn, to quote it, or to record a signed-off design.";
    read_note_version = "A note the owner sends names the version it was made on; read that one.";
    which = r#"Which of the task's agents gets the message. "task" (default) is the task's own agent, the one that writes its code."#;
    task_id = r#"Task ID (numeric display ID like "42" or full UUID). The message goes to that task's running agent, or is held for its next one."#;
    guide_tool_is = r#"The design guide is the set of rules every agent that draws a design gets, in every project. A rule says how a design is presented, never what one project looks like: "Put the recommended option first, after Current" is a rule, "The sidebar is 240px wide" is not."#;
    guide_tool_rewrite = r#"A rule is a rewrite, never the owner's words copied. Keep the lasting preference, and leave out option codes, screen, project and client names, paths and code. If nothing general is left, there is no rule."#;
    guide_tool_actions = r#"The guide holds one rule per topic, and the latest preference wins, so compare yours with the whole guide first. "replace" rewrites the rule it extends or contradicts, whose opening words you pass as target: keep the parts that still hold. "drop" removes a rule the change makes pointless. "add" is only for a topic no rule covers. Then hold every other rule against your new one, and rewrite or drop each that now says otherwise, so no two rules ever disagree. "read" prints the guide in effect. One call makes one change, and its answer gives the guideVersion for the next, so wait for it. The guide is the place for this even when your own memory holds the preference. The owner is shown every change and can undo it."#;
}

/// The call that reaches a task's Design agent.
pub const DESIGN_SEND: &str = design_send!();
/// The call that reaches a task's own agent.
pub const TASK_AGENT_SEND: &str = task_agent_send!();
pub const NOTES_TOOL: &str = notes_tool!();
pub const DESIGN_GUIDE_TOOL: &str = "kangentic_design_guide";

/// What the server's instructions say of designs.
#[must_use]
pub const fn design_instructions_line(role: DesignRole) -> &'static str {
    match role {
        DesignRole::TaskAgent => concat!(
            "DESIGNS: this task has a Design agent, and it draws every design: a mockup, a design canvas, and any change or fix to one. You never draw a design or edit a canvas yourself. Send the request with ",
            design_send!(),
            ", and the owner reviews the result in the task's Artifacts view. ",
            relay_owner_notes!(),
            " Save an artifact yourself only to file your own work, such as a report, a PDF or a screenshot. Never edit code for a design. ",
            sketch_is_a_design!()
        ),
        DesignRole::Outside => concat!(
            "DESIGNS: each task here has a Design agent that draws its designs, and only the task's own agent briefs it. For a task's design (a mockup, a design canvas, a change or fix to one), send the request to that task's own agent with ",
            task_agent_send!(),
            ", and it briefs its Design agent. You never draw a design or edit a canvas yourself. Save an artifact yourself only to file your own work, such as a report, a PDF or a screenshot. Never edit code for a design. ",
            sketch_is_a_design!()
        ),
        DesignRole::Drawer | DesignRole::Unset => {
            "For a design or a mockup, only draw. Save the app's page as it is with kangentic_artifact_original, then change a copy with kangentic_artifact_save. Never edit code for it."
        }
    }
}

pub const ARTIFACT_ROUTING_LINE: &str = concat!(
    "A design (a mockup, a canvas, a change to one) is drawn by the task's Design agent: ",
    design_send!(),
    "."
);
pub const DESIGN_SAVED_ROUTING_LINE: &str = concat!(
    "You saved a design yourself. From here, send every change to it to the task's Design agent: ",
    design_send!(),
    "."
);
pub const READ_ROUTING_LINE: &str = concat!(
    "A saved version never changes. To change this design, send the change to the task's Design agent: ",
    design_send!(),
    ". ",
    relay_owner_notes!()
);
pub const OUTSIDE_ARTIFACT_ROUTING_LINE: &str = concat!(
    "A design (a mockup, a canvas, a change to one) is drawn by the task's Design agent, briefed by the task's own agent: ask that agent with ",
    task_agent_send!(),
    "."
);
pub const OUTSIDE_DESIGN_SAVED_ROUTING_LINE: &str = concat!(
    "You saved a design yourself. From here, send every change to it to the task's own agent, which briefs its Design agent: ",
    task_agent_send!(),
    "."
);
pub const OUTSIDE_READ_ROUTING_LINE: &str = concat!(
    "A saved version never changes. To change this design, ask the task's own agent, which briefs its Design agent: ",
    task_agent_send!(),
    "."
);

/// The line at the end of a tool's answer about an artifact. `saved_design` is whether the caller just
/// saved a design itself.
#[must_use]
pub const fn artifact_routing_line(
    role: Option<DesignRole>,
    saved_design: bool,
) -> Option<&'static str> {
    match (role, saved_design) {
        (Some(DesignRole::TaskAgent), true) => Some(DESIGN_SAVED_ROUTING_LINE),
        (Some(DesignRole::TaskAgent), false) => Some(ARTIFACT_ROUTING_LINE),
        (Some(DesignRole::Outside), true) => Some(OUTSIDE_DESIGN_SAVED_ROUTING_LINE),
        (Some(DesignRole::Outside), false) => Some(OUTSIDE_ARTIFACT_ROUTING_LINE),
        _ => None,
    }
}

/// The line at the end of a read of a saved version.
#[must_use]
pub const fn read_routing_line(role: Option<DesignRole>) -> Option<&'static str> {
    match role {
        Some(DesignRole::TaskAgent) => Some(READ_ROUTING_LINE),
        Some(DesignRole::Outside) => Some(OUTSIDE_READ_ROUTING_LINE),
        _ => None,
    }
}

/// When a message reaches the Design agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignSendArrival {
    Delivered,
    AfterTurn,
    Starting,
}

/// The answer to a send that reached the Design agent.
#[must_use]
pub fn design_send_reply(display_id: Number, arrival: DesignSendArrival) -> String {
    let when = match arrival {
        DesignSendArrival::Starting => {
            "is starting, and gets your message when it is at its input box."
        }
        DesignSendArrival::AfterTurn => "gets your message when its turn ends.",
        DesignSendArrival::Delivered => "has your message.",
    };
    format!(
        "Task #{display_id}'s Design agent {when} It draws and saves the canvas, and the owner reviews it in the task's Artifacts view and sends it notes there. Do not wait for it, check on it, or draw anything. Tell the owner the design is on its way."
    )
}

/// Why a send to a Design agent is turned down.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DesignSendRefusal {
    #[error(
        "{}",
        "No Design agent is set, so there is nobody to send this to. The owner chooses one in Settings, Artifacts. Until then, draw the design yourself with kangentic_artifact_original and kangentic_artifact_save."
    )]
    NoneSet,
    #[error(
        "{}",
        "Refused: you are a Design agent, and a Design agent sends no messages. Draw what you were asked for and save it. The owner reads your canvas in the Artifacts view and sends you notes there."
    )]
    FromDesignAgent,
    #[error("{}", concat!("This session belongs to no task, and a task's Design agent takes briefs only from that task's own agent. Send your request to the task's own agent instead: ", task_agent_send!(), ". It briefs its Design agent."))]
    NoTask,
    #[error(
        "{}",
        "Your own task is in another project, and only a task's own agent briefs its Design agent. Leave taskId out and pass `project` naming your own task's project."
    )]
    OtherProject,
    #[error("{}", r#"agent: "design" takes taskId and no sessionId: a task has one Design agent, and Kangentic finds it."#)]
    TakesNoSession,
    /// The number of the task, or whatever the caller named it by.
    #[error(
        "Refused: task #{0}'s Design agent takes briefs only from task #{0}'s own agent, which plans the task. Send your request to that agent instead: {call} and taskId \"{0}\", written as a request for it to brief its Design agent.",
        call = task_agent_send_call!()
    )]
    NotYourTask(String),
    #[error(
        "Task #{0} is in To Do, where it has no folder for a Design agent to draw in. Move it out of To Do, then send again."
    )]
    InToDo(Number),
    #[error(
        "Task #{0} is done, so its Design agent is not started. Move it out of Done, then send again."
    )]
    InDone(Number),
}

pub const TASK_AGENT_SAVE_DESCRIPTION: &str = concat!(
    save_own_work!(),
    " Do not use it for a design. A mockup, a design canvas with options to pick from, and any change or fix to one are drawn by the task's Design agent: send what you want with ",
    design_send!(),
    ", and never write or edit a canvas yourself. A design is anything the owner reviews or picks from before it is built. ",
    save_path_shapes!(),
    " ",
    save_versions!()
);
pub const OUTSIDE_SAVE_DESCRIPTION: &str = concat!(
    save_own_work!(),
    " Do not use it for a design. A mockup, a design canvas with options to pick from, and any change or fix to one are drawn by the task's Design agent, which only the task's own agent briefs: ask that agent with ",
    task_agent_send!(),
    ", and never write or edit a canvas yourself. A design is anything the owner reviews or picks from before it is built. ",
    save_path_shapes!(),
    " ",
    save_versions!()
);

/// What the artifact tools say of themselves to an agent that routes designs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactToolTexts {
    pub save_description: &'static str,
    pub original_lead: &'static str,
    pub kit_lead: &'static str,
    pub read_description: &'static str,
    pub list_tail: &'static str,
}

const TASK_AGENT_TEXTS: ArtifactToolTexts = ArtifactToolTexts {
    save_description: TASK_AGENT_SAVE_DESCRIPTION,
    original_lead: concat!(
        "Starts a design from the app as it is now. Starting a design is the task's Design agent's work: send the request with ",
        design_send!(),
        " instead, unless the owner told you to draw this one yourself."
    ),
    kit_lead: concat!(
        "Captures the app's styles and markup for a real drawing. Drawing a design is the task's Design agent's work: send the request with ",
        design_send!(),
        " instead, unless the owner told you to draw this one yourself."
    ),
    read_description: concat!(
        read_lead!(),
        " Do not copy and edit a design: a change to a canvas goes to the task's Design agent with ",
        design_send!(),
        ". ",
        read_note_version!()
    ),
    list_tail: concat!(
        "To have a design changed, send the change to the task's Design agent with ",
        design_send!(),
        "."
    ),
};

const OUTSIDE_TEXTS: ArtifactToolTexts = ArtifactToolTexts {
    save_description: OUTSIDE_SAVE_DESCRIPTION,
    original_lead: concat!(
        "Starts a design from the app as it is now. Starting a design is the task's Design agent's work, briefed by the task's own agent: ask that agent with ",
        task_agent_send!(),
        " instead, unless the owner told you to draw this one yourself."
    ),
    kit_lead: concat!(
        "Captures the app's styles and markup for a real drawing. Drawing a design is the task's Design agent's work, briefed by the task's own agent: ask that agent with ",
        task_agent_send!(),
        " instead, unless the owner told you to draw this one yourself."
    ),
    read_description: concat!(
        read_lead!(),
        " Do not copy and edit a design: a change to a canvas goes to the task's own agent, which briefs its Design agent, with ",
        task_agent_send!(),
        ". ",
        read_note_version!()
    ),
    list_tail: concat!(
        "To have a design changed, ask the task's own agent, which briefs its Design agent, with ",
        task_agent_send!(),
        "."
    ),
};

/// `None` for an agent that draws, which the tools' own texts are for.
#[must_use]
pub const fn artifact_tool_texts(role: DesignRole) -> Option<ArtifactToolTexts> {
    match role {
        DesignRole::TaskAgent => Some(TASK_AGENT_TEXTS),
        DesignRole::Outside => Some(OUTSIDE_TEXTS),
        DesignRole::Drawer | DesignRole::Unset => None,
    }
}

/// The start of the send tool's description.
#[must_use]
pub const fn send_description_lead(role: DesignRole) -> &'static str {
    match role {
        DesignRole::Drawer => {
            "You are a Design agent, so this tool is not for you: a Design agent sends no messages, and a send from you is refused. The owner reads your canvas in the Artifacts view."
        }
        DesignRole::Unset => "",
        DesignRole::Outside => {
            r#"To have a task's design drawn or changed (a mockup, a design canvas, a change or fix to one), send the request to that task's own agent: agent: "task" (the default) and its taskId. That agent plans the task and briefs its Design agent; only it may. Write the request so the task's agent can act on it alone: what to draw or change, which canvas and option, and why. Otherwise, steer another task's agent, as follows."#
        }
        DesignRole::TaskAgent => {
            r#"Two uses. First, have a design drawn or changed: pass agent: "design" and the message goes to your task's Design agent, the only agent that draws designs (a mockup, a design canvas, a change or fix to one). Write that message as a brief: what to draw, the open decisions by number, where the real screens are in the code or the app, and what to leave alone. Kangentic puts its design guide ahead of the first message a Design agent gets and one line about its job ahead of each, the one case where a message is not delivered exactly as written, so do not explain layout rules. It is one way: the Design agent does not answer you, and the owner reviews its work in the Artifacts view. A design for another task goes to that task's own agent (agent: "task"), which briefs its own Design agent. Second, steer another task's agent, as follows."#
        }
    }
}

/// What the send tool says of its `agent`.
#[must_use]
pub const fn send_agent_parameter(role: DesignRole) -> &'static str {
    match role {
        DesignRole::Drawer => concat!(which!(), " A Design agent's send is refused either way."),
        DesignRole::Unset => concat!(
            which!(),
            r#" "design" is the task's Design agent, which the owner sets in Settings, Artifacts. None is set now, so "design" is refused and you draw a design yourself with kangentic_artifact_original and kangentic_artifact_save."#
        ),
        DesignRole::Outside => concat!(
            which!(),
            r#" Send a task's design requests to "task": its own agent briefs its Design agent. "design" is the task's Design agent, which takes briefs only from that task's own agent. "#,
            sketch_is_a_design!()
        ),
        DesignRole::TaskAgent => concat!(
            which!(),
            r#" "design" is your task's Design agent, which draws its designs: use it for any request to draw, mock up, change or fix a design or a canvas. With "design" the agent is started if it is not running and the message is never held. "#,
            sketch_is_a_design!()
        ),
    }
}

/// What the send tool says of its `taskId`.
#[must_use]
pub const fn send_task_id_parameter(role: DesignRole) -> &'static str {
    match role {
        DesignRole::TaskAgent => concat!(
            task_id!(),
            " With agent: \"design\" you may omit it to mean your own task."
        ),
        _ => task_id!(),
    }
}

pub const NOTES_DESCRIPTION: &str = concat!(
    "Relay what the owner said about one saved version of a design to the task's Design agent: the option they picked, or their notes on it. The words go as a note on that version, the same as one the owner sends in the Artifacts view: the Design agent gets the version's files and draws the next version, and the owner sees the note on it marked as sent by you. Pass the owner's words as they wrote them. For a new design or a new brief, use ",
    design_send!(),
    " instead. Only the task's own agent may relay."
);

/// What the notes tool says of itself.
#[must_use]
pub const fn notes_description(role: Option<DesignRole>) -> &'static str {
    match role {
        Some(DesignRole::TaskAgent) => NOTES_DESCRIPTION,
        Some(DesignRole::Outside) => concat!(
            "Only a task's own agent relays the owner's pick or notes on a saved design version, and a call from you is refused. To pass the owner's words on, or to have a design drawn or changed, ask the task's own agent with ",
            task_agent_send!(),
            "."
        ),
        _ => {
            "Only a task's own agent uses this, to pass the owner's pick or notes on a saved design version to the agent that draws it. A call from you is refused."
        }
    }
}

/// What the design guide tool says of itself.
#[must_use]
pub const fn design_guide_description(role: DesignRole, has_own_task: bool) -> &'static str {
    match (role, has_own_task) {
        (DesignRole::TaskAgent, _) => concat!(
            guide_tool_is!(),
            r#" "read" prints it. Only the task's Design agent changes it, from a note the owner sends on a design in the Artifacts view, and any other call from you is refused."#
        ),
        (DesignRole::Drawer, _) | (_, true) => concat!(
            guide_tool_is!(),
            " ",
            r#"Judge each note the owner sends on your artifact, in the same turn, and never ask them about it. A note about how the canvas is presented (its order, its size, how much detail it holds, how options compare) is a lasting preference even when it is about this canvas: save it as a rule, with the noteId the message gives for that note. A pick, feedback on the app being designed, and a request for this one design, such as more options on it, are not. A note that could be about the screens of the app itself, such as what its users will read or find, is about the app. "Add this to the design guide" always counts. When unsure, save nothing and keep drawing."#,
            " ",
            guide_tool_rewrite!(),
            " ",
            guide_tool_actions!()
        ),
        _ => concat!(
            guide_tool_is!(),
            " ",
            r#"Use it when the owner tells you in this terminal how designs should be presented, such as their order, size or amount of detail, without asking first. "Add this to the design guide" always counts. A request for one design is not a rule. It needs a message they typed in this turn, and takes no noteId. Call it with "read" first, since you were not given the guide."#,
            " ",
            guide_tool_rewrite!(),
            " ",
            guide_tool_actions!()
        ),
    }
}

pub const NOTES_FOR_EVALUATION_PARAMETER: &str = "For testing and evaluation runs only, never for real work. Lets a session outside the task relay straight to that task's Design agent. Each use is logged.";

/// The answer to notes that reached the Design agent.
#[must_use]
pub fn notes_relay_reply(
    display_id: Number,
    version: Number,
    artifact_name: &str,
    starting: bool,
) -> String {
    let when = if starting {
        format!(
            "is starting, and gets the owner's words as notes on v{version} of \"{artifact_name}\" when it is at its input box."
        )
    } else {
        format!("has the owner's words as notes on v{version} of \"{artifact_name}\".")
    };
    format!(
        "Task #{display_id}'s Design agent {when} It draws the next version, and the owner sees it in the Artifacts view. Do not wait for it, check on it, or draw anything."
    )
}

pub const SEND_FOR_EVALUATION_PARAMETER: &str = r#"For testing and evaluation runs only, never for real work. With agent: "design", lets a session outside the task send straight to that task's Design agent. Each use is logged."#;
