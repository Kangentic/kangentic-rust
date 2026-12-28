//! The two desktop services Chromium asks on Linux to keep the computer from sleeping, in its order.

use std::env;

use zbus::Connection;

use super::stay_awake::STAY_AWAKE_REASON;

/// The flag of GNOME's `Inhibit` for "do not suspend".
const SUSPEND: u32 = 4;

struct Service {
    name: &'static str,
    path: &'static str,
    interface: &'static str,
    uninhibit: &'static str,
}

const GNOME: Service = Service {
    name: "org.gnome.SessionManager",
    path: "/org/gnome/SessionManager",
    interface: "org.gnome.SessionManager",
    uninhibit: "Uninhibit",
};

const FREEDESKTOP: Service = Service {
    name: "org.freedesktop.PowerManagement",
    path: "/org/freedesktop/PowerManagement/Inhibit",
    interface: "org.freedesktop.PowerManagement.Inhibit",
    uninhibit: "UnInhibit",
};

/// A request that holds until it is released.
pub(super) struct Inhibitor {
    connection: Connection,
    service: &'static Service,
    cookie: u32,
}

/// None on a desktop that offers neither service, as with Chromium.
pub(super) async fn inhibit() -> Option<Inhibitor> {
    let connection = match Connection::session().await {
        Ok(connection) => connection,
        Err(error) => {
            tracing::warn!("[STAY-AWAKE] No session bus: {error}");
            return None;
        }
    };
    for service in [&GNOME, &FREEDESKTOP] {
        if !has_owner(&connection, service).await.unwrap_or(false) {
            continue;
        }
        match ask(&connection, service).await {
            Ok(cookie) => {
                return Some(Inhibitor {
                    connection,
                    service,
                    cookie,
                });
            }
            Err(error) => tracing::warn!("[STAY-AWAKE] {} refused: {error}", service.name),
        }
    }
    None
}

async fn has_owner(connection: &Connection, service: &Service) -> zbus::Result<bool> {
    let bus = Some("org.freedesktop.DBus");
    let reply = connection
        .call_method(
            bus,
            "/org/freedesktop/DBus",
            bus,
            "NameHasOwner",
            &(service.name,),
        )
        .await?;
    reply.body().deserialize()
}

async fn ask(connection: &Connection, service: &Service) -> zbus::Result<u32> {
    let program = env::args_os().next().unwrap_or_default();
    let program = program.to_string_lossy();
    let (name, path, interface) = (Some(service.name), service.path, Some(service.interface));
    let reply = if service.name == GNOME.name {
        // The 0 stands for no window.
        let body = (&*program, 0_u32, STAY_AWAKE_REASON, SUSPEND);
        connection
            .call_method(name, path, interface, "Inhibit", &body)
            .await?
    } else {
        let body = (&*program, STAY_AWAKE_REASON);
        connection
            .call_method(name, path, interface, "Inhibit", &body)
            .await?
    };
    reply.body().deserialize()
}

impl Inhibitor {
    pub(super) async fn release(self) {
        let Service {
            name,
            path,
            interface,
            uninhibit,
        } = self.service;
        let released = self
            .connection
            .call_method(
                Some(*name),
                *path,
                Some(*interface),
                *uninhibit,
                &(self.cookie,),
            )
            .await;
        if let Err(error) = released {
            tracing::warn!("[STAY-AWAKE] {name} did not release: {error}");
        }
    }
}
