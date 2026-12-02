//! Live tests against a local Accordance dev server, see `tools/dev-server.env.example`.
//! Run with `cargo test -p accordance-api -- --ignored` while the server is up.

use accordance_api::{
    ServerUrl, Session,
    types::{JoinVoiceState, UserVoiceState},
};
use std::{collections::HashMap, time::Duration};

fn dev_env() -> HashMap<String, String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/dev-server.env.example"
    );
    let mut values: HashMap<String, String> = std::fs::read_to_string(path)
        .expect("tools/dev-server.env.example")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect();

    // the environment wins, so CI or another machine can point elsewhere
    for (key, value) in std::env::vars() {
        if key.starts_with("ACCORDANCE_TEST_") {
            values.insert(key, value);
        }
    }

    values
}

async fn signed_in(account: u8) -> (Session, accordance_api::types::JoinedServer) {
    let env = dev_env();
    let server = ServerUrl::parse(&env["ACCORDANCE_TEST_URL"]).unwrap();
    let identity = &env[&format!("ACCORDANCE_TEST_IDENTITY_{account}")];
    let password = &env[&format!("ACCORDANCE_TEST_PASSWORD_{account}")];

    let token = accordance_api::login(&server, identity, password)
        .await
        .expect("login");
    let session = Session::connect(&server, &token).await.expect("connect");
    let handshake = session.handshake().await.expect("handshake");

    assert!(!handshake.handshake_hash.is_empty());

    let joined = session
        .join_server(&handshake.handshake_hash, None)
        .await
        .expect("joinServer");

    (session, joined)
}

#[tokio::test]
#[ignore = "needs the local Accordance dev server"]
async fn logs_in_and_joins_the_server() {
    let (session, joined) = signed_in(1).await;
    let info = session.server_info().await.expect("GET /info");

    assert_eq!(info.name, joined.server_name);
    assert!(joined.own_user_id > 0);
    assert!(joined.user_name(joined.own_user_id).is_some());
    assert!(
        joined.voice_channels().next().is_some(),
        "the default server has a voice channel"
    );
}

#[tokio::test]
#[ignore = "needs a local Accordance server with users.renewToken"]
async fn renewed_token_can_join_a_fresh_connection() {
    let (session, joined) = signed_in(1).await;

    session.renew_token().await.expect("users.renewToken");
    let renewed = session
        .reconnect()
        .await
        .expect("connect with renewed token");
    let handshake = renewed.handshake().await.expect("renewed handshake");
    let rejoined = renewed
        .join_server(&handshake.handshake_hash, None)
        .await
        .expect("joinServer with renewed token");

    assert_eq!(rejoined.own_user_id, joined.own_user_id);
}

#[tokio::test]
#[ignore = "needs the local Accordance dev server"]
async fn joins_voice_and_others_are_told() {
    let (watcher, _) = signed_in(2).await;
    let (speaker, joined) = signed_in(1).await;
    let channel = joined.voice_channels().next().expect("a voice channel").id;

    let mut joins = watcher.on_user_join_voice().expect("subscribe");

    // subscriptions start asynchronously on the server
    tokio::time::sleep(Duration::from_millis(200)).await;

    let voice = speaker
        .join_voice(channel, JoinVoiceState::default())
        .await
        .expect("voice.join");

    assert!(
        voice.router_rtp_capabilities["codecs"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
    );

    let event: UserVoiceState = tokio::time::timeout(Duration::from_secs(5), joins.next_as())
        .await
        .expect("join event in time")
        .expect("subscription open")
        .expect("decodes");

    assert_eq!(event.channel_id, channel);
    assert_eq!(event.user_id, joined.own_user_id);

    let transport = speaker
        .create_producer_transport()
        .await
        .expect("createProducerTransport");

    assert!(!transport.id.is_empty());
    assert!(
        transport
            .ice_candidates
            .as_array()
            .is_some_and(|c| !c.is_empty())
    );

    speaker.leave_voice().await.expect("voice.leave");
}

/// the server's reason for refusing `token`, also when the refusal and the close arrive
/// before the first request
async fn refusal(token: &str) -> Option<String> {
    let env = dev_env();
    let server = ServerUrl::parse(&env["ACCORDANCE_TEST_URL"]).unwrap();
    let mut reasons = Vec::new();

    for late in [false, true] {
        let session = Session::connect(&server, token).await.expect("connect");

        if late {
            tokio::time::timeout(Duration::from_secs(5), session.closed())
                .await
                .expect("the server closes a refused connection");
        }

        reasons.push(match session.handshake().await {
            Err(accordance_api::Error::Startup(error)) => error.reason().map(str::to_owned),
            other => panic!("expected a refusal, got {other:?}"),
        });
    }

    assert_eq!(reasons[0], reasons[1]);
    reasons.remove(0)
}

#[tokio::test]
#[ignore = "needs the local Accordance dev server"]
async fn says_why_a_token_is_refused() {
    assert_eq!(
        refusal("bogus").await.as_deref(),
        Some("credentials_rejected")
    );
    assert_eq!(refusal("").await.as_deref(), Some("credentials_missing"));

    // an expired or revoked token, or a broken database, prepared outside the test
    if let Ok(token) = std::env::var("ACCORDANCE_TEST_REFUSED_TOKEN") {
        let expected = std::env::var("ACCORDANCE_TEST_REFUSED_REASON").unwrap();
        assert_eq!(refusal(&token).await, Some(expected));
    }
}
