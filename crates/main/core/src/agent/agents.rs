//! The agents the app knows: their names, what each can do, and how to read what they wrote.
//!
//! The adapters are the real ones, on a computer that holds nothing. Their home folder is an empty one inside the
//! data folder, they see no variable of this computer, and they find no program. So no settings, sign-in or
//! conversation of the owner's agents is read. The only program they could start is Git (`OnlyGit`).
//!
//! Which home folder, variables and programs they have is up to `starting.rs`.

use std::env::consts::EXE_SUFFIX;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_aider::AiderServices;
use kangentic_agent_antigravity::spawn as antigravity_qwen;
use kangentic_agent_bridge::KnownAdapters;
use kangentic_agent_claude::claude::accounts::ClaudeAccounts;
use kangentic_agent_claude::claude::launch::browser_servers::ClaudeBrowserServers;
use kangentic_agent_claude::claude::launch::claude_json_lock::ClaudeJsonLock;
use kangentic_agent_claude::claude::launch::cli_run::ClaudeCli;
use kangentic_agent_claude::claude::launch::safe_mode::ClaudeCliVersions;
use kangentic_agent_claude::claude::transcript::transcript_locator::ClaudeTranscriptLocator;
use kangentic_agent_claude_sessions::claude::ClaudeServices;
use kangentic_agent_claude_sessions::claude::model_picker_probe::{
    LAST_SCAN_FILE_NAME, ProbeTimings,
};
use kangentic_agent_codex::{self as codex_aider, codex::CodexServices};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::CliTargets;
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::{Files as _, SystemFiles};
use kangentic_agent_common::utility_process::off_main_pty::{OffMainPtySpawner, PtyError};
use kangentic_agent_copilot as copilot_kimi_cursor;
use kangentic_agent_core::adapter::aider::AiderAgent;
use kangentic_agent_core::adapter::antigravity::AntigravityAgent;
use kangentic_agent_core::adapter::claude::ClaudeAgent;
use kangentic_agent_core::adapter::codex::CodexAgent;
use kangentic_agent_core::adapter::copilot::CopilotAgent;
use kangentic_agent_core::adapter::cursor::CursorAgent;
use kangentic_agent_core::adapter::droid::DroidAgent;
use kangentic_agent_core::adapter::gemini::GeminiAgent;
use kangentic_agent_core::adapter::goose::GooseAgent;
use kangentic_agent_core::adapter::grok::GrokAgent;
use kangentic_agent_core::adapter::kilo::KiloAgent;
use kangentic_agent_core::adapter::kimi::KimiAgent;
use kangentic_agent_core::adapter::ollama::OllamaAgent;
use kangentic_agent_core::adapter::opencode::OpenCodeAgent;
use kangentic_agent_core::adapter::qwen::QwenAgent;
use kangentic_agent_core::adapter::warp::WarpAgent;
use kangentic_agent_core::agent_list::{AgentList, AgentListParts, BootSettle};
use kangentic_agent_core::registry::{AgentRegistry, BuiltInAgents};
use kangentic_agent_droid::DroidAdapter;
use kangentic_agent_gemini::gemini::identify_rejected_home_settings;
use kangentic_agent_launch::conversation::{MAX_PARSE_SOURCE_BYTES, TranscriptTailCache};
use kangentic_agent_mcp_http::request::caller_url::url_names_task_session_caller;
use kangentic_agent_ollama::OllamaAdapter;
use kangentic_agent_opencode::spawn as opencode_goose;
use kangentic_agent_opencode::store::{StoreAccess, SystemDatabases, untimed};
use kangentic_agent_warp::WarpAdapter;
use kangentic_boards_shared::outside::SystemHttp;
use kangentic_git_core::process::push_command::HOOK_DETAIL_CAP;
use kangentic_pty_lifecycle::wsl::{RunRelays, SystemWslTags, run_wsl};

use super::starting::{SeenByAgents, Starting};
use crate::shipped::HOOK_PROGRAM;
use crate::startup::home_install::folder_for_agents;
use crate::startup::own_homes::OwnHomes;
use kangentic_agent_core::transcripts::on_hosts::{
    AgentsWithTranscripts, HostTranscripts, host_transcripts,
};

/// `SESSION_ID_CAPTURE_CEILING_MS`, which the terminals have as a number with a fraction.
const SESSION_ID_CAPTURE_CEILING_MS: i64 = 5 * 60_000;

/// The agents, and what runs and reads for them.
#[derive(Clone)]
pub struct AgentSide {
    pub registry: Arc<AgentRegistry>,
    /// What each agent can do. None is found here.
    pub list: AgentList,
    pub targets: Arc<CliTargets>,
    pub distros: Arc<WslDistros>,
    pub runs: Arc<CliRuns>,
    pub answers: Arc<AnswerDirectories>,
    /// Answers the tool calls of a run in a distro.
    pub relays: RunRelays,
    /// Looks for the agents' programs, and finds none here.
    pub detection: Arc<DetectionServices>,
    /// What reads the agents' output needs of them.
    pub adapters: KnownAdapters,
    /// The variables that name the home of an agent's own account.
    pub homes: OwnHomes,
    /// Where each agent keeps its conversations on a host.
    pub on_hosts: Arc<HostTranscripts>,
}

/// A start that is over, for a worker: only the core itself begins one, as in the original.
pub struct NothingStarts;

impl BootSettle for NothingStarts {
    fn is_settled(&self) -> bool {
        true
    }

    fn when_settled(&self) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async {})
    }
}

pub fn no_terminal() -> OffMainPtySpawner {
    Arc::new(|_, _, _| {
        Box::pin(async { Err(PtyError::Failed("the core opens no terminal".to_owned())) })
    })
}

/// What the agents take for the user's home, an empty folder of the core's own.
pub fn home_folder(data_folder: &Path) -> String {
    data_folder.join("home").display().to_string()
}

impl AgentSide {
    /// `boot` says when the start has calmed down.
    pub fn new(
        starting: &Starting,
        data_folder: &Path,
        boot: Arc<dyn BootSettle>,
    ) -> io::Result<Self> {
        let platform = Platform::current();
        let (off_main, temp) = (
            Arc::clone(&starting.off_main),
            starting.temp_directory.clone(),
        );
        let SeenByAgents {
            home,
            environment,
            look_up,
            trusted_only_below,
        } = starting.agents.clone();
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let distros = Arc::new(WslDistros::new(run_wsl(off_main.clone()), clock.clone()));
        let tags = Arc::new(SystemWslTags);
        let targets = CliTargets::new(off_main.clone(), distros.clone(), tags, platform);
        let relays = RunRelays::default();
        let relay = relays.clone();
        let relay =
            Arc::new(move |directory: &str, events_path: &str| relay.start(directory, events_path));
        let targets = Arc::new(targets.with_environment(environment.clone()));
        let mut detection = DetectionServices::new(
            Arc::new(SystemFiles),
            off_main.clone(),
            distros.clone(),
            targets.clone(),
            clock.clone(),
            platform,
        );
        detection.environment = environment.clone();
        detection.look_up = look_up;
        let detection = Arc::new(detection);
        let runs = Arc::new(CliRuns::new(
            off_main.clone(),
            targets.clone(),
            Arc::new(SystemFiles),
            platform,
        ));
        let answers = Arc::new(AnswerDirectories::new(
            Arc::new(SystemFiles),
            clock.clone(),
            platform,
            None,
            &temp,
        ));
        let tails = Arc::new(TranscriptTailCache::default());
        let shipped = folder_for_agents()?;
        let program = shipped.join(format!("{HOOK_PROGRAM}{EXE_SUFFIX}"));
        let hook = AgentHook::new(&program.to_string_lossy(), platform);
        let plugins = opencode_goose::PluginFolders {
            program: shipped.display().to_string(),
            working: std::env::current_dir()?.display().to_string(),
        };
        let zone = TimeZone::system();

        let claude_machine = kangentic_agent_claude::Machine {
            disk: Arc::new(SystemFiles),
            clock: clock.clone(),
            platform,
            zone: zone.clone(),
            home: home.clone(),
            temp_directory: temp.clone(),
            environment: environment.clone(),
        };
        let codex_machine = codex_aider::Machine {
            disk: Arc::new(SystemFiles),
            clock: clock.clone(),
            platform,
            zone: zone.clone(),
            home: home.clone(),
            temp: temp.clone(),
            environment: environment.clone(),
        };
        let services = copilot_kimi_cursor::AgentServices {
            machine: copilot_kimi_cursor::Machine {
                disk: Arc::new(SystemFiles),
                file_times: Arc::new(SystemFiles),
                clock,
                platform,
                environment: environment.clone(),
                home: home.clone(),
                time_zone: zone,
            },
            detection: detection.clone(),
            runs: runs.clone(),
            answers: answers.clone(),
            start_run_relay: relay.clone(),
            hook: hook.clone(),
            limits: copilot_kimi_cursor::Limits {
                hook_detail_cap: HOOK_DETAIL_CAP,
                session_id_capture_ceiling_ms: SESSION_ID_CAPTURE_CEILING_MS,
                parse_window_bytes: MAX_PARSE_SOURCE_BYTES,
            },
            names_task_session,
        };
        let stored = opencode_goose::AdapterServices {
            disk: Arc::new(SystemFiles),
            store: StoreAccess {
                files: Arc::new(SystemFiles),
                databases: Arc::new(SystemDatabases),
                time_sync_work: untimed(),
            },
            detection: detection.clone(),
            targets: targets.clone(),
            runs: runs.clone(),
            answers: answers.clone(),
            http: Arc::new(SystemHttp::new().map_err(io::Error::other)?),
            hook: hook.clone(),
            start_hook_inbox: relay.clone(),
            plugins,
            platform,
            environment: environment.clone(),
            home: home.clone(),
        };
        let google = antigravity_qwen::AdapterServices {
            disk: Arc::new(SystemFiles),
            detection: detection.clone(),
            targets: targets.clone(),
            runs: runs.clone(),
            hook: hook.clone(),
            open_pty: no_terminal(),
            birth_time: antigravity_qwen::system_birth_time(),
            platform,
            environment: environment.clone(),
            home: home.clone(),
            temp_directory: temp.clone(),
            names_task_session: Arc::new(names_task_session),
            identify_rejected_home_settings: Arc::new(move |output, settings| {
                identify_rejected_home_settings(output, settings, platform)
            }),
        };
        let config_path = data_folder.join("config.json").display().to_string();
        let droid = DroidAdapter::new(
            claude_machine.clone(),
            detection.clone(),
            runs.clone(),
            hook.clone(),
            config_path.clone(),
        );
        let cli = ClaudeCli::new(off_main, targets.clone(), platform, environment);
        let (cli, versions) = (Arc::new(cli), Arc::new(ClaudeCliVersions::default()));
        let lock = ClaudeJsonLock::new(claude_machine.clone());
        let accounts = ClaudeAccounts::new(
            claude_machine.clone(),
            cli.clone(),
            versions.clone(),
            lock.clone(),
            Arc::new(|path: &str| SystemFiles.read_text(path)),
            Arc::new(|from: &str, to: &str| SystemFiles.rename(from, to)),
        );
        let claude = ClaudeServices {
            detection: detection.clone(),
            runs: runs.clone(),
            cli,
            versions,
            lock,
            accounts: Arc::new(accounts),
            browser_servers: Arc::new(ClaudeBrowserServers::new(claude_machine.clone())),
            locator: ClaudeTranscriptLocator::new(claude_machine.clone()),
            tails: tails.clone(),
            private_files: Arc::new(SystemFiles),
            hook: hook.clone(),
            config_path,
            last_scan_path: Some(data_folder.join(LAST_SCAN_FILE_NAME).display().to_string()),
            names_task_session,
            start_run_relay: relay.clone(),
            open_pty_here: no_terminal(),
            probe_timings: ProbeTimings::default(),
            machine: claude_machine.clone(),
        };
        let claude = Arc::new(ClaudeAgent::new(claude));
        if let Some(folder) = trusted_only_below {
            claude.adapter().trust().change_only_below(&folder);
        }
        let codex = Arc::new(CodexAgent::new(CodexServices {
            machine: codex_machine.clone(),
            detection: detection.clone(),
            runs: runs.clone(),
            hook: hook.clone(),
            tails: tails.clone(),
        }));
        let gemini = Arc::new(GeminiAgent::new(services.clone()));
        let opencode = Arc::new(OpenCodeAgent::new(stored.clone()));
        let qwen = Arc::new(QwenAgent::new(google.clone()));
        let kimi = Arc::new(KimiAgent::new(services.clone()));
        let droid = Arc::new(DroidAgent::new(droid));
        let grok = Arc::new(GrokAgent::new(services.clone()));
        let antigravity = Arc::new(AntigravityAgent::new(google));
        let kilo = Arc::new(KiloAgent::new(stored.clone()));
        let adapters = KnownAdapters {
            claude: Arc::clone(claude.adapter()),
            claude_machine: claude_machine.clone(),
            codex: Arc::clone(codex.adapter()),
            codex_machine: codex_machine.clone(),
            gemini: Arc::clone(gemini.adapter()),
            opencode: Arc::clone(opencode.adapter()),
            qwen: Arc::clone(qwen.adapter()),
            kimi: Arc::clone(kimi.adapter()),
            droid: Arc::clone(droid.adapter()),
            grok: Arc::clone(grok.adapter()),
            antigravity: Arc::clone(antigravity.adapter()),
            kilo: Arc::clone(kilo.adapter()),
        };

        let for_the_list = detection.clone();
        let aider = Arc::new(AiderAgent::new(AiderServices {
            machine: codex_machine,
            detection: detection.clone(),
            runs: runs.clone(),
            hook,
            tails,
        }));
        let cursor = Arc::new(CursorAgent::new(services.clone()));
        let copilot = Arc::new(CopilotAgent::new(services));
        let goose = Arc::new(GooseAgent::new(stored));
        let on_hosts = Arc::new(host_transcripts(&AgentsWithTranscripts {
            claude: &claude,
            codex: &codex,
            gemini: &gemini,
            aider: &aider,
            cursor: &cursor,
            copilot: &copilot,
            qwen: &qwen,
            droid: &droid,
            grok: &grok,
            antigravity: &antigravity,
            kimi: &kimi,
            opencode: &opencode,
            goose: &goose,
        }));
        let registry = BuiltInAgents {
            claude,
            codex,
            gemini,
            aider,
            cursor,
            warp: Arc::new(WarpAgent::new(WarpAdapter::new(
                claude_machine,
                detection.clone(),
            ))),
            copilot,
            opencode,
            qwen,
            kimi,
            droid,
            ollama: Arc::new(OllamaAgent::new(OllamaAdapter::new(
                detection,
                runs.clone(),
                &home,
            ))),
            grok,
            antigravity,
            goose,
            kilo,
        };
        let registry: Arc<AgentRegistry> = Arc::new(registry.into());
        let list = AgentList::new(AgentListParts::new(
            Arc::clone(&registry),
            &for_the_list,
            boot,
        ));
        Ok(Self {
            homes: OwnHomes::at_the_start(&registry, data_folder, starting.login_shell.clone()),
            registry,
            list,
            targets,
            distros,
            runs,
            answers,
            relays,
            detection: for_the_list,
            adapters,
            on_hosts,
        })
    }
}

fn names_task_session(url: &str) -> bool {
    url_names_task_session_caller(Some(url))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use kangentic_agent_bridge::runtime::AgentRuntime;
    use kangentic_agent_bridge::{BridgedAgents, agents_of_host};
    use kangentic_agent_claude_sessions::adapter::SettingsChangeSpec;
    use kangentic_ipc_task_lifecycle::app::Agents as _;
    use kangentic_pty_host::core::agent::TerminalAgent;
    use kangentic_run_guard::RunGuard;

    use super::*;

    /// What a `runtime` has, in the words of the original's object.
    fn parts_of(runtime: &dyn AgentRuntime) -> String {
        let telemetry = runtime.session_parser();
        let ids = runtime.session_id();
        let history = runtime.session_history();
        let mut parts = vec![format!("{:?}", telemetry.activity_source().unwrap())];
        let mut has = |name: &str, is_there: bool| {
            if is_there {
                parts.push(name.to_owned());
            }
        };
        has("idleEndsTurn", telemetry.idle_prompt_ends_open_turn());
        has("status", runtime.status_file().is_some());
        has("sessionStart", telemetry.reads_session_start_hooks());
        has("fromHook", ids.is_some_and(|ids| ids.reads_hook()));
        has("fromOutput", ids.is_some_and(|ids| ids.reads_output()));
        has("fromFilesystem", ids.is_some_and(|ids| ids.scans_folder()));
        has(
            "withinSpawnWindow",
            ids.is_some_and(|ids| ids.filesystem_match_within_spawn_window()),
        );
        has(
            "atFirstPrompt",
            ids.is_some_and(|ids| ids.conversation_starts_at_first_prompt()),
        );
        has("followsMoves", telemetry.follows_session_start_moves());
        has("store", runtime.session_id_store().is_some());
        has("login", runtime.session_id_login().is_some());
        has("hookLoad", runtime.session_id_hook_load().is_some());
        has("history", history.is_some());
        has(
            "rewritten",
            history.is_some_and(|history| history.is_full_rewrite()),
        );
        has("historyGuesses", !runtime.history_suppresses_output_guess());
        has("streamGuesses", !runtime.stream_suppresses_output_guess());
        has("everyTurn", runtime.records_every_turn(Some("99.0.0")));
        has("longPaste", runtime.long_paste_shown_as().is_some());
        parts.join(" ")
    }

    fn read_in_terminal(agent: &dyn TerminalAgent) -> String {
        let mut parts = Vec::new();
        let mut has = |name: &'static str, is_there: bool| {
            if is_there {
                parts.push(name);
            }
        };
        has("activity", agent.output_activity().is_some());
        has("fromOutput", agent.prints_session_id());
        has("stream", agent.stream_parser().is_some());
        has("historyView", agent.history_view().is_some());
        parts.join(" ")
    }

    /// `qwen-code-adapter.ts` asks Gemini's reader, because the two refuse a settings file in the same words.
    #[tokio::test]
    async fn qwen_says_that_it_refused_the_settings_of_the_user() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let starting = Starting::new(&guard, folder.path()).unwrap();
        let known = AgentSide::new(&starting, folder.path(), Arc::new(NothingStarts)).unwrap();
        let settings = Path::new(&starting.agents.home).join(".qwen/settings.json");
        let output = format!(
            "Error in {}: Unexpected token\r\nPlease fix the configuration file(s) and try again.\r\n",
            Platform::current().normalize(&settings.to_string_lossy())
        );
        let qwen = known.registry.get("qwen").unwrap();
        assert!(qwen.identify_user_setup_failure(&output).is_some());
        let another = output.replace("settings.json", "other.json");
        assert!(qwen.identify_user_setup_failure(&another).is_none());
    }

    /// `seedCacheFromLastScan` in `model-picker-probe.ts`.
    #[tokio::test]
    async fn claude_knows_the_models_that_the_app_found_before_it_was_started_again() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let starting = Starting::new(&guard, folder.path()).unwrap();
        let claude = || {
            let known = AgentSide::new(&starting, folder.path(), Arc::new(NothingStarts)).unwrap();
            known.adapters.claude
        };
        let change = SettingsChangeSpec {
            model: Some("Opus".to_owned()),
            model_changed: true,
            effort: None,
            effort_changed: false,
        };
        assert_eq!(claude().injection_sequence(&change), ["/model Opus"]);
        let kept = serde_json::json!({
            "cliPath": "claude",
            "fetchedAtMs": 1,
            "scan": { "models": ["claude-opus-5-5"], "aliases": [{ "id": "opus", "resolvesTo": "claude-opus-5-5" }] },
        });
        std::fs::write(
            folder.path().join("model-picker-last-scan.json"),
            kept.to_string(),
        )
        .unwrap();
        assert_eq!(claude().injection_sequence(&change), ["/model opus"]);
    }

    /// The tables are the `runtime` blocks of `src/main/agent/adapters/<agent>/`, read by hand.
    #[tokio::test]
    async fn each_agent_is_read_as_the_original_reads_it() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let starting = Starting::new(&guard, folder.path()).unwrap();
        let known = AgentSide::new(&starting, folder.path(), Arc::new(NothingStarts)).unwrap();
        let agents = BridgedAgents::new(&known.registry, |name| known.adapters.runtime_of(name));
        assert_eq!(agents.names(), known.registry.list());

        let names = agents.names();
        let runtimes: BTreeMap<&str, String> = names
            .iter()
            .map(|name| {
                (
                    name.as_str(),
                    parts_of(&*known.adapters.runtime_of(name).unwrap()),
                )
            })
            .collect();
        let expected = BTreeMap::from([
            ("aider", "Pty history rewritten"),
            (
                "antigravity",
                "HooksAndPty idleEndsTurn status fromHook fromOutput atFirstPrompt store login hookLoad",
            ),
            ("claude", "Hooks status sessionStart history"),
            (
                "codex",
                "HooksAndPty status fromHook fromOutput fromFilesystem withinSpawnWindow atFirstPrompt store login \
                 hookLoad history historyGuesses streamGuesses everyTurn longPaste",
            ),
            ("copilot", "HooksAndPty status"),
            ("cursor", "HooksAndPty status fromHook fromOutput"),
            (
                "droid",
                "HooksAndPty idleEndsTurn status sessionStart fromHook fromFilesystem followsMoves",
            ),
            (
                "gemini",
                "HooksAndPty status fromHook fromOutput fromFilesystem history rewritten",
            ),
            ("goose", "HooksAndPty status streamGuesses"),
            ("grok", "HooksAndPty status history streamGuesses"),
            (
                "kilo",
                "HooksAndPty status sessionStart fromHook fromFilesystem atFirstPrompt followsMoves store hookLoad",
            ),
            (
                "kimi",
                "HooksAndPty fromOutput fromFilesystem atFirstPrompt store login history",
            ),
            ("ollama", "Pty"),
            (
                "opencode",
                "HooksAndPty status fromHook fromOutput fromFilesystem atFirstPrompt store hookLoad",
            ),
            (
                "qwen",
                "HooksAndPty status sessionStart fromHook fromOutput followsMoves history",
            ),
            ("warp", "Pty"),
        ]);
        let runtimes: BTreeMap<&str, &str> = runtimes
            .iter()
            .map(|(name, parts)| (*name, parts.as_str()))
            .collect();
        assert_eq!(runtimes, expected);

        let home = folder.path().display().to_string();
        let of_host = agents_of_host(copilot_kimi_cursor::Machine::system(home));
        let read: BTreeMap<&str, String> = names
            .iter()
            .map(|name| (name.as_str(), read_in_terminal(&*of_host(name).unwrap())))
            .collect();
        let expected = [
            ("aider", "activity"),
            ("antigravity", "activity fromOutput"),
            ("claude", "historyView"),
            ("codex", "activity fromOutput stream"),
            ("copilot", "activity stream"),
            ("cursor", "activity fromOutput stream"),
            ("droid", "activity"),
            ("gemini", "activity fromOutput"),
            ("goose", "activity stream"),
            ("grok", "activity stream"),
            ("kilo", "activity"),
            ("kimi", "activity fromOutput"),
            ("ollama", "activity"),
            ("opencode", "activity fromOutput"),
            ("qwen", "activity fromOutput"),
            ("warp", "activity"),
        ];
        assert_eq!(
            read,
            expected
                .map(|(name, parts)| (name, parts.to_owned()))
                .into()
        );
    }
}
