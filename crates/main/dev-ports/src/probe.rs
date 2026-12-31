//! The probe over real sockets.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use tokio::net::{TcpListener, TcpSocket};

use super::PortProbe;

/// How long the whole probe may take before the port counts as used.
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);

/// Asks this computer. It connects to both loopback addresses first, because opening 127.0.0.1 works on Windows
/// while another program listens on `::1` or on every address. Then it opens the port for a moment.
#[derive(Debug, Clone, Copy, Default)]
pub struct LoopbackProbe;

impl PortProbe for LoopbackProbe {
    fn is_free(&self, port: u16) -> BoxFuture<'_, bool> {
        async move {
            let probe = async {
                let answered = connects((Ipv4Addr::LOCALHOST, port).into()).await
                    || connects((Ipv6Addr::LOCALHOST, port).into()).await;
                !answered && TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.is_ok()
            };
            tokio::time::timeout(PROBE_TIMEOUT, probe)
                .await
                .unwrap_or(false)
        }
        .boxed()
    }
}

async fn connects(address: SocketAddr) -> bool {
    let socket = match address {
        SocketAddr::V4(_) => TcpSocket::new_v4(),
        SocketAddr::V6(_) => TcpSocket::new_v6(),
    };
    let Ok(socket) = socket else {
        return false;
    };
    #[cfg(windows)]
    refuse_at_once::set(&socket);
    socket.connect(address).await.is_ok()
}

/// Windows tries a refused connection again for about two seconds, longer than the probe may take, so every free
/// port would count as used. Node turns that off for a loopback address, and so does this.
#[cfg(windows)]
mod refuse_at_once {
    use std::os::windows::io::AsRawSocket;

    use tokio::net::TcpSocket;
    use windows::Win32::Networking::WinSock::{
        SIO_TCP_INITIAL_RTO, SOCKET, TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS,
        TCP_INITIAL_RTO_PARAMETERS, WSAIoctl,
    };

    pub(super) fn set(socket: &TcpSocket) {
        let parameters = TCP_INITIAL_RTO_PARAMETERS {
            Rtt: TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS,
            // The C constant is wider than the field, and C cuts it to its low byte.
            MaxSynRetransmissions: TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS.to_le_bytes()[0],
        };
        let length = u32::try_from(size_of_val(&parameters)).unwrap_or_default();
        let mut returned = 0;
        // SAFETY: the socket is open for as long as it is borrowed. The input is a live value of the length
        // given, there is no output buffer, and the call is not overlapped.
        let failed = unsafe {
            WSAIoctl(
                SOCKET(socket.as_raw_socket() as usize),
                SIO_TCP_INITIAL_RTO,
                Some((&raw const parameters).cast()),
                length,
                None,
                0,
                &raw mut returned,
                None,
                None,
            )
        };
        if failed != 0 {
            tracing::debug!("[dev-ports] could not turn off connection retries");
        }
    }
}
