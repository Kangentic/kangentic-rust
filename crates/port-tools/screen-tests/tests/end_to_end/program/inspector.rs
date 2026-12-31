//! The main process of Electron, which answers like a page: it runs a piece of JavaScript and gives back what comes of it.
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::runtime::{Builder, Runtime};
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

/// There is no `require` in the main process.
const ELECTRON: &str =
    "process.getBuiltinModule('module').createRequire(process.execPath)('electron')";

pub struct Inspector {
    runtime: Runtime,
    socket: WebSocketStream<TcpStream>,
    asked: u64,
}

impl Inspector {
    /// `address` is what Node prints: `ws://127.0.0.1:1234/<id>`.
    pub fn connect(address: &str, limit: Duration) -> Result<Self, String> {
        let runtime = Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let host = address
            .strip_prefix("ws://")
            .and_then(|rest| rest.split('/').next())
            .ok_or_else(|| format!("{address} is no address of an inspector"))?;
        let connect = async {
            let stream = TcpStream::connect(host)
                .await
                .map_err(|error| error.to_string())?;
            let (socket, _) = tokio_tungstenite::client_async(address, stream)
                .await
                .map_err(|error| error.to_string())?;
            Ok::<_, String>(socket)
        };
        let socket = runtime
            .block_on(async { timeout(limit, connect).await })
            .map_err(|_| "the inspector does not answer".to_owned())??;
        Ok(Self {
            runtime,
            socket,
            asked: 0,
        })
    }

    /// Calls a function with the module of Electron and this value, and gives back its answer.
    pub fn evaluate(
        &mut self,
        function: &str,
        argument: &Value,
        limit: Duration,
    ) -> Result<Value, String> {
        self.asked += 1;
        let id = self.asked;
        let ask = json!({
            "id": id,
            "method": "Runtime.evaluate",
            "params": {
                "expression": format!("({function})({ELECTRON}, {argument})"),
                "awaitPromise": true,
                "returnByValue": true,
            },
        });
        let socket = &mut self.socket;
        let answer = async {
            socket
                .send(Message::text(ask.to_string()))
                .await
                .map_err(|error| error.to_string())?;
            while let Some(heard) = socket.next().await {
                let heard = heard.map_err(|error| error.to_string())?;
                let Ok(text) = heard.to_text() else { continue };
                // A line that is no JSON is none of its answers.
                let heard: Value = serde_json::from_str(text).unwrap_or_default();
                if heard["id"] == id {
                    return Ok(heard);
                }
            }
            Err("the inspector has gone".to_owned())
        };
        let answer = self
            .runtime
            .block_on(async { timeout(limit, answer).await })
            .map_err(|_| "the main process does not answer".to_owned())??;
        let result = &answer["result"];
        if let Some(failure) = result.get("exceptionDetails").or(answer.get("error")) {
            return Err(failure.to_string());
        }
        Ok(result["result"]["value"].clone())
    }
}
