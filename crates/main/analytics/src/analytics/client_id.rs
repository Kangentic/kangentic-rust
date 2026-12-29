//! The install's anonymous id.

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use kangentic_protocol::crypto::primitives::bytes_to_hex;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::js;
use crate::outside::{BoxError, Files, read_json};

const APP_SALT: &str = "kangentic-analytics-v1";
/// A locked-down computer can hang the lookup, which would hold up the start.
pub const MACHINE_ID_TIMEOUT: Duration = Duration::from_millis(3000);
/// How much of the digest is the id. The server and the deletion script match on these.
pub const CLIENT_ID_LENGTH: usize = 32;

/// An id that is the same after a reinstall, differs for each user of a computer, and tells nobody
/// either one.
#[must_use]
#[expect(clippy::expect_used, reason = "an HMAC takes a key of any length")]
pub fn derive_client_id(machine_id: &str, home_folder: &str) -> String {
    let home_digest = bytes_to_hex(&Sha256::digest(home_folder));
    let mut digest =
        Hmac::<Sha256>::new_from_slice(APP_SALT.as_bytes()).expect("a key of any length");
    digest.update(format!("{machine_id}:{home_digest}").as_bytes());
    bytes_to_hex(&digest.finalize().into_bytes())
}

/// The id that an earlier start has found.
#[must_use]
pub fn cached_client_id(files: &dyn Files, cache_file: &Path) -> Option<String> {
    let cache = read_json(files, cache_file)?;
    let cached = js::text_member(&cache, "clientId").filter(|cached| !cached.is_empty())?;
    Some(js::first_units(cached, CLIENT_ID_LENGTH))
}

/// The id from the cache, else from the computer's own id, else a random one, which the cache then
/// keeps. Never fails, so the start never waits on it for longer than [`MACHINE_ID_TIMEOUT`].
pub async fn resolve_client_id(
    home_folder: &str,
    cache_file: &Path,
    files: &dyn Files,
    machine_id: impl Future<Output = Result<String, BoxError>> + Send,
    random_id: impl FnOnce() -> Uuid + Send,
) -> String {
    if let Some(cached) = cached_client_id(files, cache_file) {
        return cached;
    }
    let client_id = match tokio::time::timeout(MACHINE_ID_TIMEOUT, machine_id).await {
        Ok(Ok(machine_id)) => js::first_units(
            &derive_client_id(&machine_id, home_folder),
            CLIENT_ID_LENGTH,
        ),
        _ => random_id().simple().to_string(),
    };
    if let Some(folder) = cache_file.parent()
        && files.create_folder(folder).is_ok()
    {
        // A cache that cannot be written costs the next start one lookup.
        let _ = files.write(cache_file, &json!({ "clientId": client_id }).to_string());
    }
    client_id
}
