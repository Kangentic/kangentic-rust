//! In the original every part of the app holds the one `AgentAdapter` of an agent. The crates here each ask for the
//! part they read, by a trait of their own. [`AppAgent`] is the adapter for all of them, and [`BridgedAgents`] the
//! registry.
//!
//! Nothing here decides anything about an agent. What only one agent has is in the module with its name.

mod app_agent;
pub mod claude;
pub mod runtime;
mod session_side;

use std::collections::HashMap;
use std::rc::Rc;

use kangentic_agent_claude_sessions::claude::ClaudeAdapter;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_app_messages::command_terminals::{self as command_terminals, TerminalAgents};
use kangentic_app_messages::sessions_in_app::AsSessionAgent;
use kangentic_app_services::app::{Agents, ServiceAgent};
use kangentic_pty_host::core::agent::TerminalAgent;
use kangentic_pty_host::entry::system::AgentNamed;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_sessions::agent::SessionAgent;

pub use app_agent::AppAgent;
pub use session_side::SessionSide;

use claude::ClaudeTerminal;
use runtime::AgentRuntime;

/// `agentRegistry`, for the thread that has the sessions. A clone is the same registry.
#[derive(Clone)]
pub struct BridgedAgents(Rc<Vec<Rc<AppAgent>>>);

impl BridgedAgents {
    /// The agents of the registry in its order. `runtime_of` gives the `runtime` of the one with a name, and an agent
    /// it has none for is left out, so that no start can run one whose output nothing reads.
    #[must_use]
    pub fn new(registry: &AgentRegistry, runtime_of: impl Fn(&str) -> Option<Rc<dyn AgentRuntime>>) -> Self {
        let agents = registry.adapters().filter_map(|adapter| {
            let runtime = runtime_of(adapter.name())?;
            Some(Rc::new(AppAgent::new(adapter.clone(), runtime)))
        });
        Self(Rc::new(agents.collect()))
    }

    #[must_use]
    pub fn find(&self, name: &str) -> Option<Rc<AppAgent>> {
        use kangentic_transitions::transition_engine::LaunchAgent as _;

        self.0.iter().find(|agent| agent.name() == name).cloned()
    }

    /// Gives the session manager the agent of a start, which has it as the part that reads the output.
    ///
    /// A start only ever holds a parser that came from here. One that did not is an agent with nothing but that.
    #[must_use]
    pub fn as_session_agent(&self) -> AsSessionAgent {
        let agents = self.clone();
        Rc::new(move |parser: Rc<dyn AgentParser>| {
            let agent = parser.name().and_then(|name| agents.find(&name));
            match agent {
                Some(agent) => Rc::clone(agent.session_side()) as Rc<dyn SessionAgent>,
                None => Rc::new(Unknown(parser)),
            }
        })
    }
}

/// `agentRegistry.get(name)` of the terminal host. It needs no adapter, so the host makes none.
#[must_use]
pub fn agents_of_host() -> AgentNamed {
    let claude: Rc<dyn TerminalAgent> = Rc::new(ClaudeTerminal);
    let agents = HashMap::from([(ClaudeAdapter::NAME, claude)]);
    Box::new(move |name| agents.get(name).cloned())
}

struct Unknown(Rc<dyn AgentParser>);

impl AgentParser for Unknown {
    fn name(&self) -> Option<String> {
        self.0.name()
    }
}

impl SessionAgent for Unknown {}

impl Agents for BridgedAgents {
    fn get(&self, name: &str) -> Option<Rc<dyn ServiceAgent>> {
        self.find(name).map(|agent| agent as _)
    }

    fn names(&self) -> Vec<String> {
        use kangentic_transitions::transition_engine::LaunchAgent as _;

        self.0.iter().map(|agent| agent.name().to_owned()).collect()
    }
}

impl TerminalAgents for BridgedAgents {
    fn get(&self, name: &str) -> Option<Rc<dyn command_terminals::TerminalAgent>> {
        self.find(name).map(|agent| agent as _)
    }
}
