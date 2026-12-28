//! Saves a secret as the app does, or reads one, to compare with what Electron's `safeStorage` does under the same name:
//!
//! ```text
//! secret_round_trip seal <app> <file> <text>
//! secret_round_trip open <app> <file>
//! ```
//!
//! `scripts/port-box/window-secrets.mjs` plays both sides in the test container. `<app>` names the entry in the keyring,
//! so use a name that no real app has.

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;

    use kangentic_boards_shared::keyring_secret_store::{KeyringSecretStore, SystemKeyring};
    use kangentic_boards_shared::outside::SecretStore as _;

    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let store = |app: &str| {
        // One name for as long as this runs.
        let app: &'static str = Box::leak(app.to_owned().into_boxed_str());
        KeyringSecretStore::new(Arc::new(SystemKeyring(app)))
    };
    match words[..] {
        ["seal", app, file, text] => std::fs::write(file, store(app).encrypt(text).await?)?,
        ["open", app, file] => {
            let opened = store(app).decrypt(&std::fs::read(file)?).await?;
            println!("{}", opened.text);
        }
        _ => return Err("use: seal <app> <file> <text>, or open <app> <file>".into()),
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    println!("Windows has a store of its own, which its tests cover.");
}
