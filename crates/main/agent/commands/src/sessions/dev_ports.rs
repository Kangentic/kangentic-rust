//! The ports a task's dev servers use: `dev-port-commands.ts`.

use std::collections::{BTreeSet, HashSet};

use kangentic_dev_ports::{
    DevPortRequest, DevPortReservation, DevPortStatus, describe_dev_ports, get_dev_ports_for_task,
    reserve_dev_ports,
};
use kangentic_remote_hosts::files::host_transfer::HOST_NOT_AVAILABLE;
use kangentic_remote_link::protocol::messages::{PortForwardState, PortForwardStatus};
use kangentic_shared_domain::js::{stringify, trim};
use kangentic_shared_types::{Number, ValueLocation};
use serde_json::{Map, Value, json};

use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::task_resolver::resolve_task;

const MAX_PORTS_PER_REQUEST: u16 = 10;
const MAX_PORTS_PER_QUERY: usize = 20;

/// The id of the task the ports are for: the one named, or the caller's.
fn port_task(params: Params<'_>, context: &CommandContext) -> Result<String> {
    let named = params.text("taskId").map(trim).filter(|id| !id.is_empty());
    let own = context
        .caller
        .task_id
        .as_deref()
        .filter(|id| !id.is_empty());
    let Some(lookup) = named.or(own) else {
        return decline(
            "taskId is required here: this call comes from no task. Resolve it with kangentic_get_current_task first.",
        );
    };
    let database = context.database()?;
    match resolve_task(&context.tasks(&database), lookup)? {
        Some(task) => Ok(task.id),
        None => decline(match named {
            Some(named) => format!("No task found for \"{named}\" in this project."),
            None => {
                "Your own task is not in this project. Pass taskId, or the project your task is in."
                    .to_owned()
            }
        }),
    }
}

/// A whole number from 1 to `last`.
fn whole_number(value: &Value, last: u16) -> Option<u16> {
    let number = Number::new(value.as_f64()?).as_i64()?;
    let number = u16::try_from(number).ok()?;
    (1..=last).contains(&number).then_some(number)
}

/// The ports in use on the project's host, or why they could not be read.
async fn read_host_listening(
    context: &CommandContext,
) -> std::result::Result<HashSet<u16>, String> {
    let Some(access) = context.app.remote.host_access() else {
        return Err(HOST_NOT_AVAILABLE.to_owned());
    };
    let ports = access.listening_ports().await;
    ports
        .map(|ports| ports.into_iter().collect())
        .map_err(|error| error.message().to_owned())
}

/// The host of the project, as the forwards know it.
fn forwarding_host(context: &CommandContext) -> Result<Option<String>> {
    let Some(plan) = context.app.remote.port_forwards() else {
        return Ok(None);
    };
    plan.host_of_project(&context.project_id)
        .map_err(|error| CommandError::App(Box::new(error)))
}

fn joined(ports: &[u16]) -> String {
    let ports: Vec<String> = ports.iter().map(u16::to_string).collect();
    ports.join(", ")
}

/// `reserve_dev_ports`
pub(crate) async fn reserve_ports(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let task_id = port_task(params, context)?;
    let count = match params.given("count") {
        None => 1,
        Some(value) => match whole_number(value, MAX_PORTS_PER_REQUEST) {
            Some(count) => count,
            None => {
                return decline(format!(
                    "count must be a whole number between 1 and {MAX_PORTS_PER_REQUEST}; got {}. Ask for the ports you are about to bind, not a pool to draw from later.",
                    stringify(value)
                ));
            }
        },
    };
    let is_on_host = forwarding_host(context)?.is_some();
    let taken_on_host = if is_on_host {
        match read_host_listening(context).await {
            Ok(ports) => Some(ports),
            Err(error) => {
                return decline(format!(
                    "No ports were reserved, because the host's listening ports could not be read: {error}"
                ));
            }
        }
    } else {
        None
    };
    let app = &context.app;
    let request = DevPortRequest {
        project_id: &context.project_id,
        task_id: &task_id,
        count: count.into(),
        range: app.settings.dev_port_range()?,
        taken_on_host: taken_on_host.as_ref(),
    };
    let ports = reserve_dev_ports(&*app.dev_ports, &*app.port_probe, request).await;
    let ports = ports.map_err(|error| CommandError::App(Box::new(error)))?;
    if ports.is_empty() {
        return decline(
            "No free ports are available in the configured range. Use your project's own configured ports instead - retrying will not help, since nothing releases a port until its task or project is deleted. The range is `devServer.portRangeStart` / `devServer.portRangeEnd` in the global config.json; there is no Settings UI for it.",
        );
    }
    if is_on_host && let Some(plan) = app.remote.port_forwards() {
        plan.sync_now().await;
    }
    let host_note = if is_on_host {
        " This project runs on a remote host: start your server there on exactly this port. Kangentic forwards it to the same port on the user's computer as soon as the server is listening (within a few seconds), so http://localhost:<port> on their computer and the Browser pane reach it. Confirm with kangentic_check_dev_ports."
    } else {
        ""
    };
    let list = joined(&ports);
    let message = if ports.len() < usize::from(count) {
        format!(
            "Reserved {} of {count} requested ports: {list}. The range ran out - use your project's own configured ports for the rest.{host_note}",
            ports.len()
        )
    } else {
        let noun = if ports.len() == 1 { "port" } else { "ports" };
        let exclusive = if is_on_host {
            "They are free on the host and on the user's computer, and no other task will be given them."
        } else {
            "Nothing else on this machine will be given them."
        };
        format!("Reserved {noun} {list} for this task. {exclusive}{host_note}")
    };
    let mut data = json!({
        "ports": ports,
        "requested": count,
        "reserved": ports.len(),
        "location": location(is_on_host),
    });
    if is_on_host {
        data["onRemoteHost"] = json!(true);
    }
    Ok(CommandResponse::told(message, data))
}

const fn location(is_on_host: bool) -> ValueLocation {
    if is_on_host {
        ValueLocation::Host
    } else {
        ValueLocation::Local
    }
}

fn describe_forward(forward: &PortForwardStatus) -> String {
    let port = forward.port;
    match forward.state {
        PortForwardState::Forwarding => format!(
            "{port} (forwarding: http://localhost:{port} on the user's computer reaches your server at http://localhost:{port} on the host)"
        ),
        PortForwardState::Blocked => {
            let detail = forward
                .detail
                .as_deref()
                .unwrap_or("ssh could not forward it");
            format!("{port} (blocked: {detail})")
        }
        PortForwardState::Waiting => {
            format!("{port} (waiting: nothing is listening on the host yet)")
        }
    }
}

/// `describeHostStatus`. `None` when the ports of the host could not be read.
fn describe_host_status(status: DevPortStatus, on_host: Option<bool>) -> String {
    let Some(on_host) = on_host else {
        return format!(
            "{} (unknown: the host's listening ports could not be read)",
            status.port
        );
    };
    let words = match (status.reservation, on_host) {
        (Some(DevPortReservation::ThisTask), true) => "yours, server running on the host",
        (Some(DevPortReservation::ThisTask), false) => {
            "yours, nothing listening on the host - free to start on"
        }
        (Some(DevPortReservation::OtherTask), true) => {
            "reserved by another task, server running on the host - do not use"
        }
        (Some(DevPortReservation::OtherTask), false) => "reserved by another task - do not use",
        (None, true) => {
            "a server is running on the host, not reserved, so it is not forwarded and the Browser pane cannot reach it"
        }
        (None, false) if status.listening => {
            "IN USE on the user's computer by something outside Kangentic, so a forward of it would fail"
        }
        (None, false) => {
            "free on the host and the user's computer - not reserved, nothing listening"
        }
    };
    format!("{} ({words})", status.port)
}

fn describe_status(status: DevPortStatus) -> String {
    let words = match (status.reservation, status.listening) {
        (Some(DevPortReservation::ThisTask), true) => "yours, server running",
        (Some(DevPortReservation::ThisTask), false) => {
            "yours, nothing listening - free to start on"
        }
        (Some(DevPortReservation::OtherTask), true) => {
            "reserved by another task, server running - do not use"
        }
        (Some(DevPortReservation::OtherTask), false) => "reserved by another task - do not use",
        (None, true) => "IN USE by something outside Kangentic - not reserved here, but taken",
        (None, false) => "free - not reserved, nothing listening",
    };
    format!("{} ({words})", status.port)
}

/// The ports a call asks about.
fn requested_ports(params: Params<'_>) -> Result<Vec<u16>> {
    let requested = match params.given("ports") {
        None => return Ok(Vec::new()),
        Some(Value::Array(requested)) => requested,
        Some(value) => {
            return decline(format!(
                "ports must be an array of port numbers; got {}. Omit it to report only this task's own reservations.",
                stringify(value)
            ));
        }
    };
    if requested.len() > MAX_PORTS_PER_QUERY {
        return decline(format!(
            "ports may name at most {MAX_PORTS_PER_QUERY} ports; got {}. Each one is probed, so ask about the ports you are about to bind.",
            requested.len()
        ));
    }
    let mut ports = Vec::with_capacity(requested.len());
    for value in requested {
        match whole_number(value, u16::MAX) {
            Some(port) => ports.push(port),
            None => {
                return decline(format!(
                    "ports must contain whole numbers between 1 and {}; got {}.",
                    u16::MAX,
                    stringify(value)
                ));
            }
        }
    }
    Ok(ports)
}

/// `check_dev_ports`
pub(crate) async fn check_ports(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let task_id = port_task(params, context)?;
    let requested = requested_ports(params)?;
    let app = &context.app;
    let held = get_dev_ports_for_task(&*app.dev_ports, &task_id);
    let to_probe: BTreeSet<u16> = held.iter().chain(&requested).copied().collect();
    if to_probe.is_empty() {
        return Ok(CommandResponse::told(
            "This task has no reserved ports. That is the normal state - reserve some with kangentic_reserve_dev_ports when you are about to start a server, or pass `ports` here to check whether specific ones are free.".to_owned(),
            json!({ "ports": [], "statuses": [] }),
        ));
    }
    let host_id = forwarding_host(context)?.filter(|id| !id.is_empty());
    let host_read = match &host_id {
        Some(_) => Some(read_host_listening(context).await),
        None => None,
    };
    let on_host = |port: u16| match &host_read {
        Some(Ok(ports)) => Some(ports.contains(&port)),
        _ => None,
    };
    let to_probe: Vec<u16> = to_probe.into_iter().collect();
    let statuses = describe_dev_ports(&*app.dev_ports, &*app.port_probe, &task_id, &to_probe).await;
    let describe = |status: &DevPortStatus| match host_id {
        Some(_) => describe_host_status(*status, on_host(status.port)),
        None => describe_status(*status),
    };
    let (mine, others): (Vec<DevPortStatus>, Vec<DevPortStatus>) = statuses
        .iter()
        .partition(|status| status.reservation == Some(DevPortReservation::ThisTask));
    let list = |statuses: &[DevPortStatus]| {
        let described: Vec<String> = statuses.iter().map(describe).collect();
        described.join(", ")
    };
    let mut lines = vec![if mine.is_empty() {
        "This task has no reserved ports, which is the normal state.".to_owned()
    } else {
        format!("Reserved by this task: {}.", list(&mine))
    }];
    if !others.is_empty() {
        lines.push(format!("Also checked: {}.", list(&others)));
    }
    let mut forwards = match (&host_id, app.remote.port_forwards()) {
        (Some(host_id), Some(plan)) => plan.status_of(host_id).await,
        _ => Vec::new(),
    };
    forwards.retain(|forward| mine.iter().any(|status| status.port == forward.port));
    if !forwards.is_empty() {
        let described: Vec<String> = forwards.iter().map(describe_forward).collect();
        lines.push(format!(
            "Forwarded from the host to the user's computer: {}.",
            described.join(", ")
        ));
    }
    if let Some(Err(error)) = &host_read {
        lines.push(format!(
            "The host's listening ports could not be read: {error}"
        ));
    }
    let mut data = Map::new();
    data.insert("ports".to_owned(), json!(held));
    data.insert("location".to_owned(), json!(location(host_id.is_some())));
    let statuses = statuses.iter().map(|status| {
        let listening = match host_id {
            Some(_) => json!({ "local": status.listening, "host": on_host(status.port) }),
            None => json!(status.listening),
        };
        let reservation = status.reservation.map(DevPortReservation::as_str);
        json!({ "port": status.port, "reservation": reservation, "listening": listening })
    });
    data.insert("statuses".to_owned(), statuses.collect());
    if host_id.is_some() {
        let forwards = forwards.iter().map(|forward| {
            let mut entry = json!(forward);
            // The same number on both computers.
            let url = format!("http://localhost:{}", forward.port);
            entry["localUrl"] = json!(url);
            entry["hostUrl"] = json!(url);
            entry
        });
        data.insert("forwards".to_owned(), forwards.collect());
    }
    Ok(CommandResponse::told(lines.join(" "), Value::Object(data)))
}
