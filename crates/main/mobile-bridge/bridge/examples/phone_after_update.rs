//! Lets the phones connect that somebody paired before an update, with the keys as they lie in a data folder:
//!
//! ```text
//! phone_after_update <app> <data folder> <relay> [<file of a sign-in>]
//! ```
//!
//! It reads the keys with the secret store of this system, `<app>` being the name of the entry in the keyring. For each phone it
//! prints `established <id>`, and for the file `opened <its text>`. Then it ends. It changes no file.
//!
//! The trials of an update start it (`scripts/port-moves/windows.mjs` and `scripts/port-box/move.mjs`), because an installed
//! app of a trial opens no link to a phone.

use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{SystemClock as TimerClock, Timers};
use kangentic_analytics::outside::{SystemClock, SystemFiles};
use kangentic_boards_shared::outside::{SecretFiles, SecretStore};
use kangentic_boards_shared::shared::encrypted_secret_file::{
    EncryptedSecretFile, SecretFileNames,
};
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_mobile_bridge::identity::{BridgeIdentity, IdentityParts, IdentityStore};
use kangentic_mobile_bridge::roster_store::{PairedRosterDevice, RosterParts, RosterStore};
use kangentic_mobile_bridge::session::bridge_session::{
    BridgeSession, BridgeSessionParts, SessionEvent, SessionTransport,
};
use kangentic_mobile_bridge_relay::push::registration_store::GuardedWrites;
use kangentic_mobile_bridge_relay::report::{BridgeReport, BridgeReports};
use kangentic_mobile_bridge_relay::transport::factory::TransportFactory;
use kangentic_mobile_bridge_relay::transport::proxy::{ProxyDecisions, ReadSystemProxy};
use kangentic_mobile_bridge_relay::transport::web_socket::NetworkSockets;
use kangentic_protocol::capabilities::verbs::CapabilitySet;
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_protocol::crypto::slot::derive_session_slot_id;
use kangentic_workflows::agent::agent_app::Background;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::LocalSet;

type Failure = Box<dyn Error>;

const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// The files as they are. The update that is looked at must have left them whole, so nothing here mends one.
struct OnlyRead;

impl SecretFiles for OnlyRead {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn read(&self, path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn write_json(&self, _path: &Path, _value: &Value, _source: &str) -> bool {
        false
    }

    fn copy(&self, _from: &Path, _to: &Path) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }

    fn remove(&self, _path: &Path) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

impl GuardedWrites for OnlyRead {
    fn write_json(&self, _path: &Path, _value: &Value, _source: &'static str) {}

    fn report_failure(&self, error: &io::Error, source: &'static str, stage: &'static str) {
        eprintln!("{source}, {stage}: {error}");
    }
}

struct Told;

impl BridgeReports for Told {
    fn report(&self, report: BridgeReport) {
        eprintln!("{report:?}");
    }
}

struct OnThisThread;

impl Background for OnThisThread {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        tokio::task::spawn_local(work);
    }
}

#[cfg(windows)]
fn secret_store(_app: String, data: &Path) -> Arc<dyn SecretStore> {
    use kangentic_boards_shared::windows_secret_store::WindowsSecretStore;
    Arc::new(WindowsSecretStore::new(Arc::new(OnlyRead), data))
}

#[cfg(not(windows))]
fn secret_store(app: String, _data: &Path) -> Arc<dyn SecretStore> {
    use kangentic_boards_shared::keyring_secret_store::{KeyringSecretStore, SystemKeyring};
    // One name for as long as this runs.
    let keyring = SystemKeyring(Box::leak(app.into_boxed_str()));
    Arc::new(KeyringSecretStore::new(Arc::new(keyring)))
}

fn relay(runtime: Handle) -> Result<TransportFactory, Failure> {
    let proxy = Arc::new(ReadSystemProxy);
    let clock = Arc::new(SystemClock);
    Ok(TransportFactory {
        direct: Arc::new(NetworkSockets::direct(runtime.clone())?),
        system: Arc::new(NetworkSockets::system(runtime.clone(), proxy.clone())?),
        proxies: Arc::new(ProxyDecisions::new(proxy, clock.clone(), runtime.clone())),
        on_dial_outcome: Arc::new(|_| {}),
        reports: Arc::new(Told),
        random: Arc::new(SystemRandom),
        clock,
        runtime,
    })
}

async fn connect(
    factory: &TransportFactory,
    timers: &Rc<Timers>,
    url: &str,
    identity: &BridgeIdentity,
    paired: &PairedRosterDevice,
) -> Result<(), Failure> {
    let device = paired.device();
    let own_key = &identity.static_key_pair.public_key;
    let slot = derive_session_slot_id(own_key, &device.static_public_key);
    let transport: Arc<dyn SessionTransport> = Arc::new(factory.create(url, &slot, None));
    let (tell, mut told) = mpsc::unbounded_channel();
    let session = BridgeSession::new(BridgeSessionParts {
        device_id: device.device_id.clone(),
        static_key_pair: identity.static_key_pair.clone(),
        remote_static_public_key: device.static_public_key,
        capabilities: CapabilitySet::from_names(&device.capabilities),
        transport: Arc::clone(&transport),
        on_event: Rc::new(move |_, event| {
            // Nobody listens any more once it is established.
            let _ = tell.send(event);
        }),
        timers: Rc::clone(timers),
        background: Rc::new(OnThisThread),
        random: Arc::new(SystemRandom),
        reports: Arc::new(Told),
    });
    session.start();
    transport
        .connect()
        .await
        .map_err(|error| error.to_string())?;
    loop {
        match told.recv().await {
            Some(SessionEvent::Established) => return Ok(()),
            Some(event) => eprintln!("{event:?}"),
            None => return Err("the session ended".into()),
        }
    }
}

async fn look(app: String, data: PathBuf, url: &str, sign_in: Option<&str>) -> Result<(), Failure> {
    let vault = Arc::new(SecretVault::new(secret_store(app, &data)));
    if let Some(sign_in) = sign_in {
        let names = SecretFileNames {
            path: data.join(sign_in),
            write_source: "none",
            log_prefix: "[phone-after-update]",
            noun: "sign-in",
        };
        let file = EncryptedSecretFile::new(names, Arc::clone(&vault), Arc::new(OnlyRead));
        let read = file.read(|text| Ok(Some(text.to_owned()))).await;
        let read = read.ok_or("the sign-in cannot be opened")?;
        println!("opened {}", read.value);
    }
    let identities = IdentityStore::new(IdentityParts {
        config_folder: data.clone(),
        vault,
        secret_files: Arc::new(OnlyRead),
        files: Arc::new(SystemFiles),
        random: Arc::new(SystemRandom),
        clock: Arc::new(SystemClock),
    });
    let identity = identities.load().await?;
    let identity = identity.ok_or("the keys of this computer cannot be opened")?;
    let roster = RosterStore::new(RosterParts {
        config_folder: data,
        files: Arc::new(SystemFiles),
        writes: Arc::new(OnlyRead),
        secret_files: Arc::new(OnlyRead),
        reports: Arc::new(Told),
        clock: Arc::new(SystemClock),
    });
    let phones = roster.load(&identity).devices;
    if phones.is_empty() {
        return Err("no phone is paired".into());
    }
    let timers = Rc::new(Timers::new(Rc::new(TimerClock::default())));
    let ticking = Rc::clone(&timers);
    tokio::task::spawn_local(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(20)).await;
            ticking.run_due();
        }
    });
    let factory = relay(Handle::current())?;
    for phone in &phones {
        connect(&factory, &timers, url, &identity, phone).await?;
        println!("established {}", phone.device_id());
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Failure> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (app, data, url, sign_in) = match &words[..] {
        [app, data, url] => (app, data, url, None),
        [app, data, url, sign_in] => (app, data, url, Some(sign_in.as_str())),
        _ => return Err("use: <app> <data folder> <relay> [<file of a sign-in>]".into()),
    };
    let looking = look(app.clone(), data.into(), url, sign_in);
    LocalSet::new()
        .run_until(tokio::time::timeout(LONGEST_WAIT, looking))
        .await
        .map_err(|_| "no phone connected in time")?
}
