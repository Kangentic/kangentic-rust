//! What the link to the phones has outside the core: its files, the relay, the hosts, and the push messages, which the
//! port sends to nobody.

use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::{Clock as AppClock, SystemClock as AppSystemClock, Timers};
use kangentic_agent_common::files::SystemFiles as HostFiles;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_analytics::outside::{Clock, SystemClock, SystemFiles};
use kangentic_boards_shared::outside::{Http, HttpRequest, SecretFiles};
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use kangentic_config::config::WriteFailureNotices;
use kangentic_config::disk::{DiskError, Syscall};
use kangentic_config::outside::{ReportTags, SafeWrite};
use kangentic_mobile_bridge::identity::{IdentityParts, IdentityStore};
use kangentic_mobile_bridge::report::{HandlerReports, MobileBridgeReporter};
use kangentic_mobile_bridge::roster_store::{RosterParts, RosterStore};
use kangentic_mobile_bridge::service::{
    BridgeContext, BridgeUsage, MobileBridge, MobileBridgeConfig, MobileBridgeParts,
};
use kangentic_mobile_bridge::session::forced_redial_reason::ForcedRedialReason;
use kangentic_mobile_bridge_relay::push::expo::{
    ExpoPost, ExpoPostOff, ExpoRequest, ExpoResponse, ExpoWakeChannel, Posting,
};
use kangentic_mobile_bridge_relay::push::registration_store::{
    GuardedWrites, PushRegistrationStore,
};
use kangentic_mobile_bridge_relay::report::BridgeReports;
use kangentic_mobile_bridge_relay::transport::factory::TransportFactory;
use kangentic_mobile_bridge_relay::transport::proxy::{ProxyDecisions, ReadSystemProxy};
use kangentic_mobile_bridge_relay::transport::web_socket::NetworkSockets;
use kangentic_mobile_bridge_relay::uploads::store::{
    HostCopying, ProjectHosts, UploadStore, UploadStoreParts,
};
use kangentic_protocol::crypto::random::{RandomSource, SystemRandom};
use kangentic_remote_hosts::disk::Disk as HostDisk;
use kangentic_remote_hosts::files::host_attachments::{COPY_BUDGET, copy_attachments_to_host};
use kangentic_shared_domain::file_call::system_error;
use kangentic_shared_domain::mobile_bridge::KANGENTIC_HOSTED_RELAY_URL;
use kangentic_startup::files::JsonFiles;
use serde_json::Value;
use tokio::runtime::Handle;

use super::super::hosts::HostsLater;
use crate::desk::Desk;
use crate::outside::LogUntilQuit;
use crate::reports;
use crate::shared::{Facts, OnTheDesk};

/// Where a test takes the push messages, on this computer. Without it they go nowhere.
const PUSHES_OF_A_TEST: &str = "KANGENTIC_PORT_TEST_PUSHES";

/// What the link is made of. A copy has the same parts.
#[derive(Clone)]
pub struct PhonesOutside {
    config_folder: PathBuf,
    vault: Arc<SecretVault>,
    secret_files: Arc<dyn SecretFiles>,
    http: Arc<dyn Http>,
    writes: Arc<Writes>,
    reporter: Arc<MobileBridgeReporter>,
    pub phone_reports: Rc<HandlerReports>,
    errors: Arc<dyn ErrorReports>,
    /// The clock that the timers of the desk run by.
    pub app_clock: Rc<dyn AppClock>,
    timers: Rc<Timers>,
    runtime: Handle,
}

impl PhonesOutside {
    pub fn new(desk: &Desk, services: &ServiceParts) -> Self {
        let errors: Arc<dyn ErrorReports> = Arc::new(LogUntilQuit(Arc::clone(&desk.quitting)));
        let reporter = Arc::new(MobileBridgeReporter::new(Arc::clone(&errors)));
        Self {
            config_folder: desk.databases.paths().config_dir().to_owned(),
            vault: Arc::clone(&services.vault),
            secret_files: Arc::clone(&services.files),
            http: Arc::clone(&services.http),
            writes: Arc::new(Writes {
                files: Arc::clone(&desk.writer),
                notices: Arc::clone(&desk.write_failures),
            }),
            phone_reports: Rc::new(HandlerReports {
                reporter: Arc::clone(&reporter),
                facts: Rc::new(Facts),
            }),
            reporter,
            errors,
            app_clock: Rc::new(AppSystemClock::default()),
            timers: Rc::clone(&desk.timers),
            runtime: desk.runtime.clone(),
        }
    }

    /// `new MobileBridgeService(..)`, switched off, and `attachContext`.
    pub fn link(
        &self,
        context: BridgeContext,
    ) -> Result<Rc<MobileBridge>, Box<dyn std::error::Error>> {
        let random: Arc<dyn RandomSource> = Arc::new(SystemRandom);
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let files = Arc::new(SystemFiles);
        let reports: Arc<dyn BridgeReports> = self.reporter.clone();
        let relay = TransportFactory {
            direct: Arc::new(NetworkSockets::direct(self.runtime.clone())?),
            system: Arc::new(NetworkSockets::system(
                self.runtime.clone(),
                Arc::new(ReadSystemProxy),
            )?),
            proxies: Arc::new(ProxyDecisions::new(
                Arc::new(ReadSystemProxy),
                Arc::clone(&clock),
                self.runtime.clone(),
            )),
            on_dial_outcome: Arc::new(|dial| {
                if let Some(reports) = reports::here() {
                    reports.reporting.add_relay_dial_breadcrumb(&dial);
                }
            }),
            reports: Arc::clone(&reports),
            random: Arc::clone(&random),
            clock: Arc::clone(&clock),
            runtime: self.runtime.clone(),
        };
        let link = MobileBridge::new(
            MobileBridgeConfig {
                enabled: false,
                relay_url: KANGENTIC_HOSTED_RELAY_URL.to_owned(),
            },
            MobileBridgeParts {
                identities: Rc::new(IdentityStore::new(IdentityParts {
                    config_folder: self.config_folder.clone(),
                    vault: Arc::clone(&self.vault),
                    secret_files: Arc::clone(&self.secret_files),
                    files: files.clone(),
                    random: Arc::clone(&random),
                    clock: Arc::clone(&clock),
                })),
                vault: Arc::clone(&self.vault),
                roster: Arc::new(RosterStore::new(RosterParts {
                    config_folder: self.config_folder.clone(),
                    files: files.clone(),
                    writes: self.writes.clone(),
                    secret_files: Arc::clone(&self.secret_files),
                    reports: Arc::clone(&reports),
                    clock: Arc::clone(&clock),
                })),
                registrations: Arc::new(PushRegistrationStore::new(
                    &self.config_folder,
                    files,
                    self.writes.clone(),
                    Arc::clone(&reports),
                )),
                relay: Rc::new(relay),
                wake_channel: Arc::new(ExpoWakeChannel::new(self.pushes())),
                usage: Rc::new(CountsNothing),
                dev_pairing: None,
                reports,
                phone_reports: self.phone_reports.clone(),
                verb_reports: Arc::clone(&self.errors),
                facts: Rc::new(Facts),
                random,
                clock,
                app_clock: Rc::clone(&self.app_clock),
                timers: Rc::clone(&self.timers),
                background: Rc::new(OnTheDesk),
                runtime: self.runtime.clone(),
            },
        );
        link.attach_context(context);
        Ok(link)
    }

    fn pushes(&self) -> Arc<dyn ExpoPost> {
        pushes_to(&self.http, std::env::var(PUSHES_OF_A_TEST).ok())
    }
}

/// Where the push messages go: to an address of this computer, or nowhere.
fn pushes_to(http: &Arc<dyn Http>, address: Option<String>) -> Arc<dyn ExpoPost> {
    match address {
        Some(address) if is_this_computer(&address) => Arc::new(PushesOfATest {
            http: Arc::clone(http),
            address,
        }),
        _ => Arc::new(ExpoPostOff),
    }
}

/// Whether the address is `http://<an address of this computer>:<port>/..`.
fn is_this_computer(address: &str) -> bool {
    let host = address
        .strip_prefix("http://")
        .and_then(|rest| rest.split('/').next());
    let host = host
        .and_then(|host| host.rsplit_once(':'))
        .map(|(host, _)| host);
    host.and_then(|host| host.parse::<IpAddr>().ok())
        .is_some_and(|host| host.is_loopback())
}

/// Hands each push message to a test, in place of the service.
struct PushesOfATest {
    http: Arc<dyn Http>,
    address: String,
}

impl ExpoPost for PushesOfATest {
    fn post(&self, request: ExpoRequest) -> Posting {
        let http = Arc::clone(&self.http);
        let mut asked = HttpRequest::post(&self.address, request.body);
        for (name, value) in request.headers {
            asked = asked.header(name, value);
        }
        Box::pin(async move {
            let mut answer = http.send(asked).await?;
            let mut bytes = Vec::new();
            while let Some(piece) = answer.body.chunk().await? {
                bytes.extend(piece);
            }
            Ok(ExpoResponse {
                status: answer.status,
                json: serde_json::from_slice(&bytes).ok(),
            })
        })
    }
}

/// The guarded writes of the app.
struct Writes {
    files: Arc<JsonFiles>,
    notices: Arc<WriteFailureNotices>,
}

impl GuardedWrites for Writes {
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) {
        // It tells of a failure itself.
        let _ = self.files.write_json(path, value, source);
    }

    fn report_failure(&self, error: &io::Error, source: &'static str, stage: &'static str) {
        let error = DiskError {
            syscall: Syscall::Open,
            path: PathBuf::new(),
            target: None,
            source: copy_of(error),
        };
        let tags = ReportTags::from([("stage", stage.to_owned())]);
        self.notices.failed(&error, source, tags);
    }
}

fn copy_of(error: &io::Error) -> io::Error {
    system_error(error)
        .raw_os_error()
        .map_or_else(|| error.kind().into(), io::Error::from_raw_os_error)
}

/// The port counts no use of anything.
struct CountsNothing;

impl BridgeUsage for CountsNothing {
    fn bridge_used(&self) {}

    fn forced_redial(&self, _reason: ForcedRedialReason) {}
}

/// The uploads of the phones.
pub fn uploads(desk: &Desk, outside: &PhonesOutside) -> UploadStore {
    UploadStore::new(UploadStoreParts {
        files: Arc::new(SystemFiles),
        hosts: Arc::new(UploadHosts(desk.hosts.clone())),
        reports: outside.reporter.clone(),
        random: Arc::new(SystemRandom),
        clock: Arc::new(SystemClock),
        runtime: desk.runtime.clone(),
    })
}

struct UploadHosts(HostsLater);

impl ProjectHosts for UploadHosts {
    /// A project that cannot be looked up is not one of this computer. The copy then fails with the reason.
    fn path_on_host(&self, project_path: &Path, local_path: &Path) -> Option<String> {
        let local = local_path.to_string_lossy();
        match self
            .0
            .project_hosts()
            .paths_of(&project_path.to_string_lossy())
        {
            Ok(paths) => paths.host_id.is_some().then(|| paths.to_agent(&local)),
            Err(_) => Some(local.into_owned()),
        }
    }

    fn copy_to_host(&self, project_path: &Path, local_path: &Path) -> HostCopying {
        let hosts = self.0.project_hosts();
        let project = project_path.to_string_lossy().into_owned();
        let files = [local_path.to_string_lossy().into_owned()];
        Box::pin(async move {
            let disk: Arc<dyn HostDisk> = Arc::new(HostFiles);
            let copying =
                copy_attachments_to_host(&hosts, &disk, Some(&project), &files, None, COPY_BUDGET);
            let failures = copying.await?;
            Ok(failures.into_iter().next().map(|failure| failure.reason))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use kangentic_boards_shared::error::NetworkFailure;
    use kangentic_boards_shared::outside::HttpResponse;
    use kangentic_run_guard::RunGuard;
    use kangentic_shared_domain::file_call::with_text;

    use super::*;
    use crate::thread::DeskThread;

    /// The report tells a full disk from a folder without rights by this number.
    #[test]
    fn a_failure_that_is_reported_keeps_the_number_of_the_system() {
        let refused = with_text(io::Error::from_raw_os_error(5), "open 'roster.json'".into());
        assert_eq!(copy_of(&refused).raw_os_error(), Some(5));
        let without = io::Error::from(io::ErrorKind::InvalidData);
        assert_eq!(copy_of(&without).kind(), io::ErrorKind::InvalidData);
    }

    /// A network that keeps the addresses it was asked for, and answers as the push service does.
    #[derive(Default)]
    struct Asked(Mutex<Vec<String>>);

    #[async_trait]
    impl Http for Asked {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
            self.0.lock().unwrap().push(request.url);
            Ok(HttpResponse::whole(200, Vec::new(), "{}"))
        }
    }

    #[tokio::test]
    async fn a_push_message_asks_nothing_of_the_network_without_an_address_of_this_computer() {
        let asked = Arc::new(Asked::default());
        let http: Arc<dyn Http> = asked.clone();
        let post = |address: Option<&str>| {
            pushes_to(&http, address.map(str::to_owned)).post(ExpoRequest {
                url: "https://exp.host/--/api/v2/push/send",
                method: "POST",
                headers: [
                    ("content-type", "application/json"),
                    ("accept", "application/json"),
                ],
                body: "{}".to_owned(),
            })
        };
        for address in [
            None,
            Some(""),
            Some("https://exp.host/--/api/v2/push/send"),
            Some("http://192.168.1.4:4100/push"),
        ] {
            // The rest of the app goes on as if it had left.
            assert_eq!(post(address).await.unwrap().status, 200, "{address:?}");
        }
        assert!(asked.0.lock().unwrap().is_empty());

        let here = "http://127.0.0.1:4100/push";
        post(Some(here)).await.unwrap();
        assert_eq!(*asked.0.lock().unwrap(), [here]);
    }

    /// An agent on a host cannot open a path of this computer. And a copy that failed has to say so, or the phone shows a
    /// file as sent that the agent never finds.
    #[tokio::test]
    async fn an_upload_for_a_project_on_a_host_goes_there_or_says_why_not() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let desk = DeskThread::start(&guard, Handle::current()).unwrap();
        let open = desk.ask(|desk| Ok((desk.hosts.clone(), desk.first_project()?.unwrap().path)));
        let (hosts, project) = open.await.unwrap();
        let hosts = UploadHosts(hosts);
        let project = PathBuf::from(project);
        let upload = project.join(".kangentic").join("uploads").join("a.txt");
        assert_eq!(hosts.path_on_host(&project, &upload), None);
        assert_eq!(hosts.copy_to_host(&project, &upload).await.unwrap(), None);

        let puts_on_host = desk.ask(|desk| {
            let sql = "INSERT INTO ssh_hosts (id, name, destination, created_at)
                       VALUES ('h', 'Box', 'dev@box', 't');
                       UPDATE projects SET remote_host_id = 'h', remote_path = '/srv/work';";
            let database = desk.databases.global().unwrap();
            database.execute_batch(sql).unwrap();
            Ok(())
        });
        puts_on_host.await.unwrap();
        assert_eq!(
            hosts.path_on_host(&project, &upload).as_deref(),
            Some("/srv/work/.kangentic/uploads/a.txt")
        );
        // The core of a test reaches no host.
        let failed = hosts.copy_to_host(&project, &upload).await.unwrap();
        assert_eq!(
            failed.as_deref(),
            Some("this project's host is not available")
        );

        let hides_projects = desk.ask(|desk| {
            let database = desk.databases.global().unwrap();
            let hides = database.execute_batch("ALTER TABLE projects RENAME TO gone");
            hides.unwrap();
            Ok(())
        });
        hides_projects.await.unwrap();
        // Nobody knows where it is, so the phone may not hear that the agent has the file.
        assert!(hosts.path_on_host(&project, &upload).is_some());
        let copied = hosts.copy_to_host(&project, &upload).await;
        assert!(!matches!(copied, Ok(None)));
        desk.finish().await;
    }

    #[test]
    fn a_push_message_leaves_this_computer_for_nobody() {
        for address in ["http://127.0.0.1:4100/push", "http://127.0.0.9:80"] {
            assert!(is_this_computer(address), "{address}");
        }
        for address in [
            "https://exp.host/--/api/v2/push/send",
            "http://192.168.1.4:4100/push",
            "http://127.0.0.1.example.com:80/",
            "http://localhost:80/",
            "http://127.0.0.1@example.com:80/",
            "",
        ] {
            assert!(!is_this_computer(address), "{address}");
        }
    }
}
