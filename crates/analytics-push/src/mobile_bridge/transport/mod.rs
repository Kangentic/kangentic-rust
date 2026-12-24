//! The connection to a relay, which passes encrypted frames between this computer and a phone.
//!
//! [`relay_client::RelayClient`] dials, and dials again. A [`socket::WebSocketStack`] is what it dials
//! with. [`factory::TransportFactory`] puts the two together as the app uses them.

pub mod factory;
pub mod proxy;
pub mod relay_client;
pub mod socket;
pub mod web_socket;
