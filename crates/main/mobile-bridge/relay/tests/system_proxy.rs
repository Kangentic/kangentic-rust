//! The proxy settings of the computer, read for real. It is a program of its own, because it sets variables of
//! its whole process.

use kangentic_mobile_bridge_relay::transport::proxy::{ReadSystemProxy, SystemProxy};

/// Behind a company's proxy the relay is only reached through it, with the password the settings carry.
#[test]
fn takes_the_proxy_and_its_password_from_the_computers_settings() {
    // SAFETY: the only test of this program, before it has a runtime or any other thread of its own.
    unsafe {
        std::env::set_var("HTTPS_PROXY", "http://user:pass@127.0.0.1:3128");
        std::env::set_var("NO_PROXY", "");
        std::env::remove_var("no_proxy");
        std::env::remove_var("REQUEST_METHOD");
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        let found = ReadSystemProxy
            .resolve("https://relay.example.com")
            .await
            .unwrap()
            .expect("a proxy");
        assert_eq!(found.address.host(), Some("127.0.0.1"));
        assert_eq!(found.address.port_u16(), Some(3128));
        let password = found.authorization.expect("the password");
        assert_eq!(password.to_str().unwrap(), "Basic dXNlcjpwYXNz");

        // This computer is never reached through a proxy, whatever the settings say.
        let own = ReadSystemProxy.resolve("http://localhost:4000").await;
        assert!(own.unwrap().is_none());
    });
}
