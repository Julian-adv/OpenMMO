use super::*;

#[test]
fn handshake_accepts_matching_protocol_version() {
    let mut state = ConnectionState::new(Ipv4Addr::LOCALHOST.into());
    let responses = handle_handshake(
        &client_info(onlinerpg_shared::PROTOCOL_VERSION, "cli"),
        &mut state,
    );

    assert!(responses.is_some_and(|r| r.is_empty()));
    assert_eq!(state.client_kind, Some(ClientKind::Cli));
    assert!(!state.must_close);
    // Later messages pass through once the handshake is done.
    assert!(handle_handshake(&ClientMessage::Heartbeat, &mut state).is_none());
}

#[test]
fn handshake_refuses_a_stale_dungeon_layout() {
    // Both shapes a mismatch takes: a build stamped with someone else's
    // generator, and one predating the stamp entirely.
    for version in [
        onlinerpg_shared::stamp_layout_version("test")
            .replace(onlinerpg_shared::LAYOUT_VERSION, "0000000000000000"),
        "0.1.0".to_string(),
    ] {
        let mut state = ConnectionState::new(Ipv4Addr::LOCALHOST.into());
        let responses = handle_handshake(
            &ClientMessage::ClientInfo {
                protocol_version: onlinerpg_shared::PROTOCOL_VERSION,
                client_kind: "cli".to_string(),
                client_version: version.clone(),
            },
            &mut state,
        );

        assert!(is_auth_error(&responses), "{version} should be refused");
        assert!(state.must_close);
        assert!(state.client_kind.is_none());
    }
}

#[test]
fn handshake_refuses_other_protocol_versions() {
    for version in [
        onlinerpg_shared::PROTOCOL_VERSION - 1,
        onlinerpg_shared::PROTOCOL_VERSION + 1,
    ] {
        let mut state = ConnectionState::new(Ipv4Addr::LOCALHOST.into());
        let responses = handle_handshake(&client_info(version, "cli"), &mut state);

        assert!(is_auth_error(&responses), "v{version} should be refused");
        assert!(state.must_close);
        assert!(state.client_kind.is_none());
    }
}

#[test]
fn handshake_refuses_messages_sent_before_client_info() {
    let mut state = ConnectionState::new(Ipv4Addr::LOCALHOST.into());
    let responses = handle_handshake(
        &ClientMessage::AuthenticateNpc {
            account_name: "npc_x".into(),
            npc_token: "t".into(),
        },
        &mut state,
    );

    assert!(is_auth_error(&responses));
    assert!(state.must_close);
}

#[test]
fn handshake_buckets_unknown_client_kinds() {
    let mut state = ConnectionState::new(Ipv4Addr::LOCALHOST.into());
    handle_handshake(
        &client_info(onlinerpg_shared::PROTOCOL_VERSION, "totally-made-up"),
        &mut state,
    );

    assert_eq!(state.client_kind, Some(ClientKind::Other));
}

#[test]
fn an_undecodable_message_names_the_variant_it_claims() {
    let unit_for_struct = rmp_serde::to_vec(&"RequestRespawn").unwrap();
    let error = onlinerpg_shared::messages::deserialize_client_msg(&unit_for_struct).unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid type: unit variant, expected struct variant"
    );
    assert_eq!(
        super::protocol::claimed_variant(&unit_for_struct),
        Some("RequestRespawn")
    );

    let structured =
        onlinerpg_shared::messages::serialize_client_msg(&ClientMessage::StopPlayerAttack {
            request_id: 7,
        })
        .unwrap();
    assert_eq!(
        super::protocol::claimed_variant(&structured),
        Some("StopPlayerAttack")
    );
    assert_eq!(super::protocol::claimed_variant(&[0x92, 0x01]), None);
    assert_eq!(super::protocol::claimed_variant(&[]), None);
}

#[test]
fn the_logged_head_stops_at_24_bytes() {
    let head = super::protocol::message_head_hex(&[0xab; 100]);
    assert_eq!(head.len(), 48);
    assert!(head.chars().all(|c| c == 'a' || c == 'b'));
}

#[test]
fn peer_disconnect_classification_separates_normal_drops_from_protocol_errors() {
    assert!(is_peer_disconnect(&WsError::Protocol(
        ProtocolError::ResetWithoutClosingHandshake
    )));
    assert!(is_peer_disconnect(&WsError::ConnectionClosed));
    assert!(is_peer_disconnect(&WsError::AlreadyClosed));
    for kind in [
        std::io::ErrorKind::ConnectionReset,
        std::io::ErrorKind::BrokenPipe,
        std::io::ErrorKind::UnexpectedEof,
        std::io::ErrorKind::ConnectionAborted,
    ] {
        assert!(is_peer_disconnect(&WsError::Io(std::io::Error::from(kind))));
    }

    assert!(!is_peer_disconnect(&WsError::Protocol(
        ProtocolError::InvalidOpcode(0xff)
    )));
    assert!(!is_peer_disconnect(&WsError::Io(std::io::Error::from(
        std::io::ErrorKind::TimedOut
    ))));
}
