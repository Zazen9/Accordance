//! Typed client for the parts of the Accordance server that Prototype A uses: password
//! login over HTTP, then the server and voice procedures over the tRPC WebSocket.
//!
//! mediasoup parameters (`rtpCapabilities`, `dtlsParameters`, ...) are passed through as
//! JSON values. `mediasoup-signaling` owns their meaning; this crate only carries them.

mod http;
pub mod types;

pub use http::{LoginError, login};
pub use trpc_client::{CloseInfo, Error, Subscription};

use serde::Serialize;
use serde_json::{Value, json};
use types::*;

/// a server address as the user types it (`http://host:port` or `https://host`)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerUrl {
    http: String,
}

impl ServerUrl {
    pub fn parse(address: &str) -> Result<Self, String> {
        let address = address.trim().trim_end_matches('/');

        let has_scheme = address.starts_with("http://") || address.starts_with("https://");

        if !has_scheme || address.split("://").nth(1).is_none_or(str::is_empty) {
            return Err("enter the server address with http:// or https://".into());
        }

        Ok(Self {
            http: address.to_owned(),
        })
    }

    pub fn http(&self, path: &str) -> String {
        format!("{}{path}", self.http)
    }

    /// the tRPC WebSocket lives at the server root, on the same host and port. the
    /// trailing `/` matters: without a path the query string the client appends would
    /// make an invalid request line, which the server answers with 400
    pub fn websocket(&self) -> String {
        if let Some(rest) = self.http.strip_prefix("https://") {
            format!("wss://{rest}/")
        } else {
            format!("ws://{}/", &self.http["http://".len()..])
        }
    }
}

/// one signed-in connection to a server
#[derive(Clone)]
pub struct Session {
    client: trpc_client::Client,
}

const NO_INPUT: Option<()> = None;

impl Session {
    pub async fn connect(server: &ServerUrl, token: &str) -> Result<Self, Error> {
        let client =
            trpc_client::Client::connect(&server.websocket(), json!({ "token": token })).await?;

        Ok(Self { client })
    }

    /// resolves when the server closes the connection (kicks and bans have their own codes)
    pub async fn closed(&self) -> CloseInfo {
        self.client.closed().await
    }

    pub async fn handshake(&self) -> Result<Handshake, Error> {
        self.client.query("others.handshake", NO_INPUT).await
    }

    /// the server only accepts `joinServer` on the connection that ran the handshake
    pub async fn join_server(
        &self,
        handshake_hash: &str,
        password: Option<&str>,
    ) -> Result<JoinedServer, Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Input<'a> {
            handshake_hash: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            password: Option<&'a str>,
            client_version: &'a str,
        }

        self.client
            .query(
                "others.joinServer",
                Some(Input {
                    handshake_hash,
                    password,
                    client_version: concat!("rs-", env!("CARGO_PKG_VERSION")),
                }),
            )
            .await
    }

    pub async fn join_voice(
        &self,
        channel_id: i64,
        state: JoinVoiceState,
    ) -> Result<JoinedVoice, Error> {
        self.client
            .mutation(
                "voice.join",
                Some(json!({ "channelId": channel_id, "state": state })),
            )
            .await
    }

    pub async fn leave_voice(&self) -> Result<(), Error> {
        self.mutation_without_output("voice.leave", NO_INPUT).await
    }

    pub async fn create_producer_transport(&self) -> Result<TransportOptions, Error> {
        self.client
            .mutation("voice.createProducerTransport", NO_INPUT)
            .await
    }

    pub async fn connect_producer_transport(&self, dtls_parameters: Value) -> Result<(), Error> {
        self.mutation_without_output(
            "voice.connectProducerTransport",
            Some(json!({ "dtlsParameters": dtls_parameters })),
        )
        .await
    }

    /// returns the new producer's id
    pub async fn produce(
        &self,
        transport_id: &str,
        kind: StreamKind,
        rtp_parameters: Value,
    ) -> Result<String, Error> {
        self.client
            .mutation(
                "voice.produce",
                Some(json!({
                    "transportId": transport_id,
                    "kind": kind,
                    "rtpParameters": rtp_parameters,
                })),
            )
            .await
    }

    pub async fn close_producer(&self, kind: StreamKind) -> Result<(), Error> {
        self.mutation_without_output("voice.closeProducer", Some(json!({ "kind": kind })))
            .await
    }

    pub async fn create_consumer_transport(&self) -> Result<TransportOptions, Error> {
        self.client
            .mutation("voice.createConsumerTransport", NO_INPUT)
            .await
    }

    pub async fn connect_consumer_transport(&self, dtls_parameters: Value) -> Result<(), Error> {
        self.mutation_without_output(
            "voice.connectConsumerTransport",
            Some(json!({ "dtlsParameters": dtls_parameters })),
        )
        .await
    }

    pub async fn get_producers(&self) -> Result<RemoteProducerIds, Error> {
        self.client.query("voice.getProducers", NO_INPUT).await
    }

    pub async fn consume(
        &self,
        kind: StreamKind,
        remote_id: i64,
        rtp_capabilities: Value,
    ) -> Result<Consumed, Error> {
        self.client
            .mutation(
                "voice.consume",
                Some(json!({
                    "kind": kind,
                    "remoteId": remote_id,
                    "rtpCapabilities": rtp_capabilities,
                })),
            )
            .await
    }

    pub async fn update_voice_state(&self, update: VoiceStateUpdate) -> Result<(), Error> {
        self.mutation_without_output("voice.updateState", Some(update))
            .await
    }

    /// channel scoped: the server binds it to the voice channel the user is in when it is
    /// opened, so open it after [`Self::join_voice`]
    pub fn on_new_producer(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onNewProducer", NO_INPUT)
    }

    /// channel scoped, like [`Self::on_new_producer`]
    pub fn on_producer_closed(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onProducerClosed", NO_INPUT)
    }

    pub fn on_user_join_voice(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onJoin", NO_INPUT)
    }

    pub fn on_user_leave_voice(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onLeave", NO_INPUT)
    }

    pub fn on_user_voice_state(&self) -> Result<Subscription, Error> {
        self.client.subscribe("voice.onUpdateState", NO_INPUT)
    }

    async fn mutation_without_output(
        &self,
        path: &str,
        input: Option<impl Serialize>,
    ) -> Result<(), Error> {
        // procedures that return nothing answer with `null` or no data at all
        let _: Option<Value> = self.client.mutation(path, input).await?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_the_websocket_address_from_the_server_address() {
        let local = ServerUrl::parse("http://127.0.0.1:4995/").unwrap();
        let hosted = ServerUrl::parse(" https://chat.example.com ").unwrap();

        assert_eq!(local.websocket(), "ws://127.0.0.1:4995/");
        assert_eq!(local.http("/login"), "http://127.0.0.1:4995/login");
        assert_eq!(hosted.websocket(), "wss://chat.example.com/");
    }

    #[test]
    fn rejects_an_address_without_a_scheme() {
        assert!(ServerUrl::parse("chat.example.com").is_err());
        assert!(ServerUrl::parse("https://").is_err());
    }
}
