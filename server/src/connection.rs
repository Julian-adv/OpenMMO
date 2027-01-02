use crate::auth::AuthService;
use crate::conn_limit::ConnectLimiter;
use crate::game_state::{
    encode_server_msg, parse_admin_command, parse_notice_command, EstateFurnitureMove, GameState,
    MoveGoal,
};
use crate::item_defs::AuthenticatedUseAction;
use crate::types::{ClientMessage, PlayerId, ServerMessage};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use onlinerpg_shared::ability::AbilityId;
use onlinerpg_shared::deserialize_client_msg;
use onlinerpg_shared::furniture_shop::{FurnitureTip, SHOP};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use tokio::net::TcpStream;
use tokio::sync::{broadcast, watch};
use tokio_tungstenite::{
    accept_async_with_config,
    tungstenite::{
        error::ProtocolError,
        protocol::{frame::coding::CloseCode, CloseFrame, WebSocketConfig},
        Error as WsError, Message,
    },
};
use tracing::{debug, error, info, warn};

mod account;
mod auth_context;
mod entry;
mod handshake;
mod protocol;
mod state;
mod throttle;

pub use auth_context::{token_matches, AuthContext};
use entry::{end_entry_grace, ends_entry_grace};
use protocol::{claimed_variant, handle_handshake, message_head_hex};
use state::ConnectionState;
use throttle::RATE_LIMIT_LOG;
pub use throttle::{flush_refusal_logs, REFUSAL_LOG_WINDOW};

/// How many seconds without a heartbeat before we consider the client dead.
const HEARTBEAT_TIMEOUT_SECS: u64 = 30;

/// Grace period before an unauthenticated connection is dropped. Measured
/// from connect time (not heartbeats — those are accepted pre-auth) so idle
/// sockets can't hold server resources without ever authenticating.
const UNAUTH_TIMEOUT_SECS: u64 = 60;

/// IP notices repeat while in game so a long session still sees them.
const IP_NOTICE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Caps tungstenite's 64 MiB default; legit client messages are a few KB.
const MAX_WS_MESSAGE_BYTES: usize = 64 * 1024;

/// Per-connection read buffer; the 128 KiB default is oversized for game packets.
const WS_READ_BUFFER_BYTES: usize = 16 * 1024;

/// Tighter caps until auth succeeds; legit pre-auth traffic is just auth attempts.
const UNAUTH_MAX_MESSAGE_BYTES: usize = 8 * 1024;
const UNAUTH_MAX_MESSAGES: u32 = 30;

fn close_frame(code: u16, reason: &'static str) -> Message {
    Message::Close(Some(CloseFrame {
        code: CloseCode::Library(code),
        reason: reason.into(),
    }))
}

/// Services shared by all connections.
pub struct ServerContext {
    pub geoip: crate::geoip::GeoIp,
    pub game_state: Arc<GameState>,
    pub auth_service: Arc<AuthService>,
    pub auth_ctx: Arc<AuthContext>,
    pub connect_limiter: ConnectLimiter,
    /// See doc/IP_NOTICES.md.
    pub ip_notices: Option<std::path::PathBuf>,
}

fn is_peer_disconnect(error: &WsError) -> bool {
    match error {
        WsError::Protocol(ProtocolError::ResetWithoutClosingHandshake)
        | WsError::ConnectionClosed
        | WsError::AlreadyClosed => true,
        WsError::Io(io) => matches!(
            io.kind(),
            std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::UnexpectedEof
                | std::io::ErrorKind::ConnectionAborted
        ),
        _ => false,
    }
}

fn log_ws_send_error(state: &ConnectionState, error: &WsError, context: &'static str) {
    if is_peer_disconnect(error) {
        info!(
            ip = %state.client_ip,
            account = state.account_name.as_deref(),
            player_id = state.player_id.map(PlayerId::get),
            error = %error,
            "Client disconnected while sending {context}"
        );
    } else {
        error!(
            ip = %state.client_ip,
            account = state.account_name.as_deref(),
            player_id = state.player_id.map(PlayerId::get),
            error = %error,
            "Failed to send {context} to client"
        );
    }
}

pub async fn handle_connection(
    stream: TcpStream,
    peer: SocketAddr,
    ctx: Arc<ServerContext>,
    shutdown_started: watch::Receiver<()>,
    mut shutdown: watch::Receiver<()>,
) {
    let ServerContext {
        geoip,
        game_state,
        auth_service,
        auth_ctx,
        connect_limiter,
        ip_notices,
    } = &*ctx;
    let ws_config = WebSocketConfig::default()
        .max_message_size(Some(MAX_WS_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_WS_MESSAGE_BYTES))
        .read_buffer_size(WS_READ_BUFFER_BYTES);

    let forwarded_ip: OnceLock<IpAddr> = OnceLock::new();
    let stream = handshake::HandshakeStream::new(stream, peer, &forwarded_ip);

    let handshake = tokio::select! {
        biased;
        _ = shutdown.changed() => {
            info!("Closing pending connection for server shutdown");
            return;
        }
        result = accept_async_with_config(stream, Some(ws_config)) => result,
    };
    let client_ip = forwarded_ip.get().copied().unwrap_or(peer.ip());
    let ws_stream = match handshake {
        Ok(ws) => ws,
        Err(e) => {
            error!(
                ip = %client_ip, peer_ip = %peer.ip(), error = %e,
                "WebSocket handshake failed"
            );
            return;
        }
    };

    let (mut ws_sender, mut ws_receiver) = ws_stream.split();

    // Charged here rather than at accept: behind nginx the peer address is
    // useless, and this is the first point where the real one is known.
    // Connections that skipped nginx were already charged in the accept loop.
    if peer.ip().is_loopback() && !connect_limiter.allow(client_ip) {
        if let Some(tail) = RATE_LIMIT_LOG.claim(client_ip) {
            warn!("Rate-limiting client {client_ip}: too many connections{tail}");
        }
        let _ = ws_sender
            .send(close_frame(
                onlinerpg_shared::CLOSE_CODE_RATE_LIMITED,
                "too many connections",
            ))
            .await;
        return;
    }

    debug!(ip = %client_ip, "New WebSocket connection established");

    let mut game_receiver = game_state.subscribe();
    let mut state = ConnectionState::new(client_ip);
    state.country = geoip.country(client_ip);

    let mut heartbeat_check = tokio::time::interval(std::time::Duration::from_secs(10));
    let mut unauth_message_count: u32 = 0;

    // Built once and polled by reference: rebuilding it per iteration would
    // re-register a waker on tokio's shared notify shards for every message.
    let shutdown = async move {
        let _ = shutdown.changed().await;
    };
    tokio::pin!(shutdown);

    loop {
        tokio::select! {
            biased;

            _ = &mut shutdown => {
                info!("Closing connection for server shutdown");
                break;
            }

            // A replacement login wins over buffered traffic from the stale socket.
            account_msg = async {
                match state.account_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if let Some(notice) = account_msg {
                    if let Some(bytes) = encode_server_msg(&notice.message) {
                        if notice.keep_open {
                            state.tee_owner(&bytes);
                        }
                        let _ = ws_sender.send(Message::Binary(bytes)).await;
                    }
                    if notice.keep_open {
                        continue;
                    }
                    if let Some(code) = notice.close_code {
                        let _ = ws_sender.send(close_frame(code, "client desync")).await;
                    }
                    info!(ip = %state.client_ip, account = state.account_name.as_deref(),
                        character = state.character_name.as_deref(), player_id = state.player_id.map(PlayerId::get),
                        "Session ended by the server");
                    break;
                }
            }

            // Periodic timeout checks: unauth grace period, in-game heartbeat
            _ = heartbeat_check.tick() => {
                if state.account_name.is_none()
                    && state.connected_at.elapsed().as_secs() > UNAUTH_TIMEOUT_SECS
                {
                    warn!("Dropping connection: unauthenticated after {}s ip={}", UNAUTH_TIMEOUT_SECS, state.client_ip);
                    let _ = ws_sender.send(close_frame(
                        onlinerpg_shared::CLOSE_CODE_IDLE_TIMEOUT,
                        "login did not complete in time",
                    )).await;
                    break;
                }
                if state.account_name.is_none() {
                    // World broadcasts are withheld until auth, so this ping is
                    // the only thing telling a client mid-login that the socket
                    // is still alive. Costs nothing at rest: a connection is
                    // unauthenticated for at most UNAUTH_TIMEOUT_SECS.
                    let _ = ws_sender.send(Message::Ping(Bytes::new())).await;
                }
                if (state.player_id.is_some() || state.watcher.is_some())
                    && state.last_heartbeat.elapsed().as_secs() > HEARTBEAT_TIMEOUT_SECS
                {
                    warn!(ip = %state.client_ip, account = state.account_name.as_deref(),
                        character = state.character_name.as_deref(), player_id = state.player_id.map(PlayerId::get),
                        "Heartbeat timeout");
                    let _ = ws_sender.send(close_frame(
                        onlinerpg_shared::CLOSE_CODE_IDLE_TIMEOUT,
                        "no heartbeat",
                    )).await;
                    break;
                }
                send_due_ip_notices(&mut ws_sender, ip_notices.as_deref(), &mut state).await;
                continue;
            }

            // Handle incoming messages from client
            msg = ws_receiver.next() => {
                // Metered before the type match so Text/Ping can't bypass it
                if state.account_name.is_none() {
                    if let Some(Ok(m)) = &msg {
                        unauth_message_count += 1;
                        if m.len() > UNAUTH_MAX_MESSAGE_BYTES
                            || unauth_message_count > UNAUTH_MAX_MESSAGES
                        {
                            warn!(
                                "Dropping unauthenticated connection: pre-auth limits exceeded ({} bytes, message #{}) ip={}",
                                m.len(),
                                unauth_message_count,
                                state.client_ip
                            );
                            break;
                        }
                    }
                }
                match msg {
                    Some(Ok(Message::Binary(bytes))) => {
                        match handle_client_message(
                            &bytes,
                            game_state,
                            auth_service,
                            auth_ctx,
                            &mut state,
                        )
                        .await
                        {
                            Ok(responses) => {
                                let mut send_failed = false;
                                for response in responses {
                                    let Some(bytes) = encode_server_msg(&response) else {
                                        continue;
                                    };
                                    state.tee_owner(&bytes);
                                    if let Err(e) = ws_sender.send(Message::Binary(bytes)).await {
                                        log_ws_send_error(&state, &e, "direct response");
                                        send_failed = true;
                                        break;
                                    }
                                }
                                if send_failed {
                                    break;
                                }
                                send_due_ip_notices(&mut ws_sender, ip_notices.as_deref(), &mut state).await;
                                if state.must_close {
                                    debug!("Closing connection: failed protocol handshake");
                                    // Short reason: 123-byte cap. The full
                                    // hint went out as the AuthError above.
                                    let _ = ws_sender
                                        .send(close_frame(
                                            onlinerpg_shared::CLOSE_CODE_PROTOCOL_MISMATCH,
                                            "protocol mismatch",
                                        ))
                                        .await;
                                    break;
                                }
                            }
                            Err(e) => {
                                error!(ip = %state.client_ip, account = state.account_name.as_deref(),
                                    character = state.character_name.as_deref(),
                                    player_id = state.player_id.map(PlayerId::get), error = %e,
                                    variant = claimed_variant(&bytes),
                                    len = bytes.len(), head = %message_head_hex(&bytes),
                                    "Closing connection: undecodable client message");
                                let _ = ws_sender
                                    .send(close_frame(
                                        onlinerpg_shared::CLOSE_CODE_CLIENT_DESYNC,
                                        "undecodable message",
                                    ))
                                    .await;
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) => {
                        info!(ip = %state.client_ip, account = state.account_name.as_deref(),
                            player_id = state.player_id.map(PlayerId::get), "Client requested close");
                        break;
                    }
                    Some(Err(e)) => {
                        if is_peer_disconnect(&e) {
                            info!(ip = %state.client_ip, account = state.account_name.as_deref(),
                                player_id = state.player_id.map(PlayerId::get), error = %e,
                                "Client disconnected");
                        } else {
                            warn!(ip = %state.client_ip, account = state.account_name.as_deref(),
                                player_id = state.player_id.map(PlayerId::get), error = %e,
                                "WebSocket error");
                        }
                        break;
                    }
                    None => {
                        info!(ip = %state.client_ip, account = state.account_name.as_deref(),
                            player_id = state.player_id.map(PlayerId::get), "WebSocket stream ended");
                        break;
                    }
                    _ => {}
                }
            }

            // Handle game state broadcasts
            broadcast_msg = game_receiver.recv() => {
                match broadcast_msg {
                    // Drop world state for unauthenticated sockets (info leak)
                    Ok(_) if state.account_name.is_none() => {}
                    Ok(msg) => {
                        if let Err(e) = ws_sender.send(Message::Binary(msg.bytes.clone())).await {
                            log_ws_send_error(&state, &e, "message");
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        info!("Game state broadcast channel closed");
                        break;
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        warn!(ip = %state.client_ip, account = state.account_name.as_deref(),
                            player_id = state.player_id.map(PlayerId::get), skipped,
                            "Client lagged behind");
                    }
                }
            }

            // Handle direct messages to this player
            direct_msg = async {
                match state.direct_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if let Some(bytes) = direct_msg {
                    state.tee_owner(&bytes);
                    let _ = ws_sender.send(Message::Binary(bytes)).await;
                }
            }

            watch_msg = async {
                match state.watcher.as_mut() {
                    Some(watcher) => watcher.rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                let Some(bytes) = watch_msg else {
                    info!(ip = %state.client_ip, account = state.account_name.as_deref(),
                        "Watch closed by the server");
                    break;
                };
                if ws_sender.send(Message::Binary(bytes)).await.is_err() {
                    break;
                }
            }
        }
    }

    if let Some(account_name) = state.account_name.as_deref() {
        if let Some(watch) = state.owner_watch.take() {
            let current = match state.account_session_id {
                Some(session_id) => {
                    game_state
                        .is_current_account_session(account_name, session_id)
                        .await
                }
                None => true,
            };
            if let Some(id) = state.player_id.filter(|_| current) {
                watch.left(id);
                game_state.unwatch_player(id);
            }
            game_state.release_account_watch(account_name, watch);
        }
        if let Some(watcher) = state.watcher.take() {
            game_state.release_account_watch(account_name, watcher.watch);
        }
    }
    state.clear_deferred_session(game_state);

    // Once the drain starts, `persist_shutdown_snapshot` owns persistence for
    // every connected player and needs these maps left populated to see them.
    if !shutdown_started.has_changed().unwrap_or(true) {
        if let (Some(account_name), Some(session_id)) =
            (state.account_name.as_deref(), state.account_session_id)
        {
            game_state
                .end_account_session(account_name, session_id, auth_service)
                .await;
        }
    }

    if let Some(token) = state.cape_upload_token.take() {
        game_state.cape_textures().close_session(&token).await;
    }

    info!(
        ip = %state.client_ip, account = state.account_name.as_deref(),
        character = state.character_name.as_deref(), player_id = state.player_id.map(PlayerId::get),
        "Connection handler finished"
    );
}

/// Debug/cheat messages every new Debug* variant must be added to; anything
/// listed here is dropped before dispatch unless the connection is admin.
fn requires_admin(msg: &ClientMessage) -> bool {
    match msg {
        ClientMessage::DebugTeleport { .. }
        | ClientMessage::DebugDropItem { .. }
        | ClientMessage::DebugSetTime { .. }
        | ClientMessage::DebugResetDungeonProps { .. }
        | ClientMessage::DebugPreviewUi { .. }
        | ClientMessage::QuerySeasonalEvents
        | ClientMessage::SetSeasonalEvent { .. } => true,
        ClientMessage::ChatMessage { message } => {
            parse_notice_command(message).is_some() || parse_admin_command(message).is_some()
        }
        _ => false,
    }
}

/// Sends this IP's operator notices once due and schedules the next round.
async fn send_due_ip_notices<S>(
    sender: &mut S,
    path: Option<&std::path::Path>,
    state: &mut ConnectionState,
) where
    S: futures_util::Sink<Message> + Unpin,
{
    let now = std::time::Instant::now();
    let Some(path) = path.filter(|_| state.next_ip_notice.is_some_and(|due| due <= now)) else {
        return;
    };
    state.next_ip_notice = Some(now + IP_NOTICE_INTERVAL);
    let notices = crate::ip_notices::notices_for(path, state.client_ip).await;
    if notices.is_empty() {
        return;
    }
    info!(ip = %state.client_ip, account = state.account_name.as_deref(),
        character = state.character_name.as_deref(), count = notices.len(), "Sent IP notices");
    for message in notices {
        if let Some(bytes) = encode_server_msg(&ServerMessage::OperatorNotice { message }) {
            let _ = sender.send(Message::Binary(bytes)).await;
        }
    }
}

/// A watcher may heartbeat, resync, place a marker, or sync camera yaw;
/// everything else is dropped.
async fn watcher_message(game_state: &GameState, state: &mut ConnectionState, msg: ClientMessage) {
    let Some(watcher) = &state.watcher else {
        return;
    };
    match msg {
        ClientMessage::Heartbeat => state.last_heartbeat = std::time::Instant::now(),
        ClientMessage::ResyncWorld => {
            let watched = watcher.watch.player();
            if let Some(id) = watched.filter(|_| watcher.watch.resync_due()) {
                game_state.reset_world_view(&id).await;
            }
        }
        ClientMessage::WatchMarker {
            x,
            y,
            z,
            floor_level,
        } if x.is_finite() && y.is_finite() && z.is_finite() => {
            if let Some(id) = watcher
                .watch
                .player()
                .filter(|_| watcher.watch.marker_due())
            {
                game_state
                    .send_direct_message(
                        &id,
                        ServerMessage::WatchMarker {
                            x,
                            y,
                            z,
                            floor_level,
                        },
                    )
                    .await;
            }
        }
        ClientMessage::WatchCamera { yaw } if yaw.is_finite() => {
            if let Some(id) = watcher
                .watch
                .player()
                .filter(|_| watcher.watch.camera_due())
            {
                game_state
                    .send_direct_message(&id, ServerMessage::WatchCamera { yaw })
                    .await;
            }
        }
        _ => {}
    }
}

async fn pawnshop_visitor(state: &mut ConnectionState, game_state: &GameState) -> Option<PlayerId> {
    let id = state.require_in_game("pawnshop request")?;
    if state.pawnshop_limiter.allow() {
        return Some(id);
    }
    game_state
        .refuse_pawn(&id, onlinerpg_shared::pawnshop::PawnRefusal::Busy)
        .await;
    None
}

async fn handle_client_message(
    message: &[u8],
    game_state: &Arc<GameState>,
    auth_service: &Arc<AuthService>,
    auth_ctx: &Arc<AuthContext>,
    state: &mut ConnectionState,
) -> Result<Vec<ServerMessage>, Box<dyn std::error::Error + Send + Sync>> {
    let mut client_msg: ClientMessage = deserialize_client_msg(message)?;
    client_msg.clean_player_text(state.is_admin);

    if let Some(responses) = handle_handshake(&client_msg, state) {
        return Ok(responses);
    }

    if state.watcher.is_some() {
        watcher_message(game_state, state, client_msg).await;
        return Ok(vec![]);
    }

    if matches!(
        client_msg,
        ClientMessage::Authenticate { .. }
            | ClientMessage::AuthenticateNpc { .. }
            | ClientMessage::WatchAccount { .. }
    ) && state.account_name.is_some()
    {
        warn!(ip = %state.client_ip, account = state.account_name.as_deref(),
            "Client is already authenticated");
        return Ok(vec![ServerMessage::AuthError {
            message: "Already authenticated".to_string(),
        }]);
    }

    if requires_admin(&client_msg) && !state.is_admin {
        warn!(
            ip = %state.client_ip, account = state.account_name.as_deref(),
            character = state.character_name.as_deref(), player_id = state.player_id.map(PlayerId::get),
            "Admin-only message rejected"
        );
        return Ok(match &state.player_id {
            Some(_) => vec![ServerMessage::SystemMessage {
                localization: None,
                message: "Admin only".to_string(),
            }],
            None => vec![],
        });
    }

    if let Some(id) = state.player_id {
        if state.awaiting_world_ready && ends_entry_grace(&client_msg) {
            end_entry_grace(game_state, state, id, &client_msg).await;
        }
        game_state.advance_goal_players(&[id]).await;
        if client_msg.blocked_while_petrified(state.is_admin) && game_state.is_petrified(&id).await
        {
            return Ok(vec![]);
        }
    }

    if client_msg.needs_account_session() {
        if let Err(refusal) = account::claim_account_session(game_state, auth_service, state).await
        {
            return Ok(refusal);
        }
    }

    match client_msg {
        ClientMessage::Heartbeat => {
            state.last_heartbeat = std::time::Instant::now();
        }
        ClientMessage::EnvReport(r) => log_env_report(state, &r),
        ClientMessage::RollCharacterStats {
            character_class,
            gender,
        } => {
            return Ok(account::roll_character_stats(
                state,
                character_class,
                gender,
            ));
        }
        ClientMessage::ClientInfo { .. }
        | ClientMessage::WatchMarker { .. }
        | ClientMessage::WatchCamera { .. } => {}

        msg @ (ClientMessage::PlayerMoveGoal { .. }
        | ClientMessage::PlayerMoveStop { .. }
        | ClientMessage::PlayerMoveDirection { .. }
        | ClientMessage::PlayerFace { .. }
        | ClientMessage::ResyncWorld
        | ClientMessage::WorldReady
        | ClientMessage::ChatMessage { .. }
        | ClientMessage::UseAbility { .. }
        | ClientMessage::PlayerAttack { .. }
        | ClientMessage::StartPlayerAttack { .. }
        | ClientMessage::StopPlayerAttack { .. }
        | ClientMessage::SetPlayerAttackSkill { .. }
        | ClientMessage::FishingCast { .. }
        | ClientMessage::FishingRespond { .. }
        | ClientMessage::FishingStop
        | ClientMessage::RequestRespawn { .. }
        | ClientMessage::RequestRespawnOptions
        | ClientMessage::SetShelterAccess { .. }) => {
            handle_combat_move_message(msg, game_state, auth_service, state).await;
        }

        msg @ (ClientMessage::Authenticate { .. }
        | ClientMessage::WatchAccount { .. }
        | ClientMessage::WatchPlaying
        | ClientMessage::AuthenticateNpc { .. }
        | ClientMessage::CreateCharacter { .. }
        | ClientMessage::DeleteCharacter { .. }
        | ClientMessage::CancelCharacterDeletion { .. }
        | ClientMessage::RenameCharacter { .. }
        | ClientMessage::EnterGame { .. }) => {
            return Ok(Box::pin(handle_account_message(
                msg,
                game_state,
                auth_service,
                auth_ctx,
                state,
            ))
            .await);
        }

        msg @ (ClientMessage::OpenDungeonChest { .. }
        | ClientMessage::BreakDungeonProp { .. }
        | ClientMessage::MineDungeonProp { .. }
        | ClientMessage::PushDungeonCart { .. }
        | ClientMessage::PullDungeonLift { .. }
        | ClientMessage::UseDungeonCrystal { .. }
        | ClientMessage::OpenDungeonProp { .. }
        | ClientMessage::DebugTeleport { .. }
        | ClientMessage::DebugDropItem { .. }
        | ClientMessage::DebugSetTime { .. }
        | ClientMessage::DebugResetDungeonProps { .. }
        | ClientMessage::DebugPreviewUi { .. }
        | ClientMessage::QuerySeasonalEvents
        | ClientMessage::SetSeasonalEvent { .. }
        | ClientMessage::InteractObject { .. }
        | ClientMessage::OpenNoticeBoard { .. }
        | ClientMessage::ReadNoticePost { .. }
        | ClientMessage::WriteNoticePost { .. }
        | ClientMessage::PeekNoticeBoard { .. }
        | ClientMessage::OpenMailbox { .. }
        | ClientMessage::ReadMail { .. }
        | ClientMessage::SendMail { .. }
        | ClientMessage::DeleteMail { .. }
        | ClientMessage::TakeDownNotices { .. }
        | ClientMessage::WriteNoticeComment { .. }
        | ClientMessage::RemoveNoticePost { .. }
        | ClientMessage::InspectAltar { .. }
        | ClientMessage::OfferAtAltar { .. }
        | ClientMessage::StartInstrument
        | ClientMessage::InstrumentNotes { .. }
        | ClientMessage::StopInteraction
        | ClientMessage::JoinDance { .. }) => {
            Box::pin(handle_dungeon_and_interaction_message(
                msg,
                game_state,
                auth_service,
                state,
            ))
            .await;
        }

        msg @ (ClientMessage::PlaceHouse { .. }
        | ClientMessage::RemoveHouse { .. }
        | ClientMessage::ToggleDoor { .. }
        | ClientMessage::SelectAmmo { .. }
        | ClientMessage::EquipItem { .. }
        | ClientMessage::UnequipItem { .. }
        | ClientMessage::SetItemLocked { .. }
        | ClientMessage::DropItems { .. }
        | ClientMessage::OpenBundle { .. }
        | ClientMessage::CloseBundle { .. }
        | ClientMessage::TakeFromBundle { .. }
        | ClientMessage::PickupStarted
        | ClientMessage::PickupItem { .. }
        | ClientMessage::PickupNearbyItems
        | ClientMessage::UseItem { .. }
        | ClientMessage::DyeCape { .. }
        | ClientMessage::UseLandDocument { .. }
        | ClientMessage::EditFence { .. }
        | ClientMessage::PatrolSweep { .. }
        | ClientMessage::PatrolScout
        | ClientMessage::PatrolStrike
        | ClientMessage::PatrolShovel
        | ClientMessage::PatrolBreakOut { .. }
        | ClientMessage::ImpoundQuery { .. }
        | ClientMessage::OfferImpound { .. }
        | ClientMessage::PatrolRollCall { .. }
        | ClientMessage::WatchShiftAccept { .. }
        | ClientMessage::WatchRackUse { .. }
        | ClientMessage::WatchRackOpen { .. }
        | ClientMessage::WatchRackMove { .. }
        | ClientMessage::WatchRackSettle { .. }
        | ClientMessage::OfferMaidDesk { .. }
        | ClientMessage::OrderInnMeal { .. }
        | ClientMessage::DeliverInnMeal { .. }
        | ClientMessage::ViewInnBill { .. }
        | ClientMessage::PayInnBill { .. }
        | ClientMessage::MaidDeskVisit { .. }
        | ClientMessage::MaidApply { .. }
        | ClientMessage::MaidWithdraw
        | ClientMessage::MaidOffer { .. }
        | ClientMessage::MaidOfferRespond { .. }
        | ClientMessage::MaidEndContract { .. }
        | ClientMessage::TakeMaidSoup { .. }
        | ClientMessage::UniformWardrobeOpen { .. }
        | ClientMessage::UniformWardrobeMove { .. }
        | ClientMessage::UniformWardrobeUse { .. }
        | ClientMessage::MercenaryDeskVisit { .. }
        | ClientMessage::MercenaryApply { .. }
        | ClientMessage::MercenaryWithdraw
        | ClientMessage::MercenaryOffer { .. }
        | ClientMessage::MercenaryOfferRespond { .. }
        | ClientMessage::MercenaryEndContract { .. }
        | ClientMessage::MercenarySetStance { .. }
        | ClientMessage::WatchShiftQuit
        | ClientMessage::WatchToolUse { .. }
        | ClientMessage::OfferWatchShift { .. }
        | ClientMessage::WatchShiftVisit { .. }
        | ClientMessage::ImpoundReclaim { .. }) => {
            Box::pin(handle_item_and_duty_message(
                msg,
                game_state,
                auth_service,
                state,
            ))
            .await;
        }

        msg @ (ClientMessage::SaveBookmark { .. }
        | ClientMessage::RenameBookmark { .. }
        | ClientMessage::DeleteBookmark { .. }
        | ClientMessage::TeleportToBookmark { .. }
        | ClientMessage::SummonPartyMember { .. }
        | ClientMessage::AskBlessing { .. }
        | ClientMessage::BlessScrolls { .. }
        | ClientMessage::ChangeAppearance { .. }
        | ClientMessage::OpenPawnshop { .. }
        | ClientMessage::BrowsePawnshop { .. }
        | ClientMessage::ListPawnItem { .. }
        | ClientMessage::BuyPawnItem { .. }
        | ClientMessage::WithdrawPawnItem { .. }
        | ClientMessage::CollectPawnProceeds { .. }
        | ClientMessage::StartLandscapingMode { .. }
        | ClientMessage::SelectFurnitureDisplay { .. }
        | ClientMessage::CheckoutFurniture { .. }
        | ClientMessage::SetEstateFurnitureText { .. }
        | ClientMessage::PlaceEstateChest { .. }
        | ClientMessage::EditLandscape { .. }
        | ClientMessage::OpenEstateChest { .. }
        | ClientMessage::StartEstateFurnitureMove { .. }
        | ClientMessage::MoveEstateFurniture { .. }
        | ClientMessage::TransferEstateItems { .. }
        | ClientMessage::ViewEstateTrophy { .. }
        | ClientMessage::RecoverEstateChest { .. }
        | ClientMessage::LandAccount { .. }
        | ClientMessage::LandDeposit { .. }
        | ClientMessage::LandWithdraw { .. }
        | ClientMessage::ApplyCapeTexture { .. }
        | ClientMessage::ReportCapeTexture { .. }
        | ClientMessage::TipHat { .. }
        | ClientMessage::ServeMeal { .. }
        | ClientMessage::EatMeal { .. }
        | ClientMessage::ClearMeal { .. }
        | ClientMessage::CreateFamily { .. }
        | ClientMessage::InviteToFamily { .. }
        | ClientMessage::RespondFamilyInvite { .. }
        | ClientMessage::LeaveFamily
        | ClientMessage::DissolveFamily { .. }
        | ClientMessage::KickFamilyMember { .. }
        | ClientMessage::SetFamilyMemberRank { .. }
        | ClientMessage::TransferFamilyHead { .. }
        | ClientMessage::ClaimFamilyHead
        | ClientMessage::SetFamilyRank { .. }
        | ClientMessage::RenameFamily { .. }
        | ClientMessage::AttachEstateToFamily { .. }
        | ClientMessage::DepositFamilyEstate { .. }
        | ClientMessage::SetActiveTitle { .. }) => {
            Box::pin(handle_estate_and_family_message(
                msg,
                game_state,
                auth_service,
                state,
            ))
            .await;
        }

        msg @ (ClientMessage::OpenShop { .. }
        | ClientMessage::CloseShop { .. }
        | ClientMessage::PartyInvite { .. }
        | ClientMessage::PartyRespond { .. }
        | ClientMessage::PlayerTradeRequest { .. }
        | ClientMessage::OpenStall { .. }
        | ClientMessage::CloseStall
        | ClientMessage::SetStallSign { .. }
        | ClientMessage::ListStallItem { .. }
        | ClientMessage::UnlistStallItem { .. }
        | ClientMessage::BuyFromStall { .. }
        | ClientMessage::SetStallBuyOrder { .. }
        | ClientMessage::RemoveStallBuyOrder { .. }
        | ClientMessage::SellToStall { .. }
        | ClientMessage::PlayerTradeRespond { .. }
        | ClientMessage::PlayerTradeSetOffer { .. }
        | ClientMessage::PlayerTradeLock { .. }
        | ClientMessage::PlayerTradeUnlock
        | ClientMessage::PlayerTradeConfirm { .. }
        | ClientMessage::PlayerTradeCancel
        | ClientMessage::PartySummonRespond { .. }
        | ClientMessage::PartyLeave
        | ClientMessage::PartyKick { .. }
        | ClientMessage::PartyPromote { .. }
        | ClientMessage::PartySetLoot { .. }
        | ClientMessage::SetFamilyEmblem { .. }
        | ClientMessage::SetFamilySeat { .. }
        | ClientMessage::SetFamilyCapeEmblem { .. }
        | ClientMessage::ProposeFamilyMerge { .. }
        | ClientMessage::InspectFamilyEmblem { .. }
        | ClientMessage::OfferBlessing { .. }
        | ClientMessage::OfferMergerPledge { .. }
        | ClientMessage::RespondFamilyMerge { .. }
        | ClientMessage::ConfirmFamilyMerge { .. }
        | ClientMessage::RequestFamilyStorageLog
        | ClientMessage::FamilyChat { .. }
        | ClientMessage::PartyChat { .. }
        | ClientMessage::FriendRespond { .. }
        | ClientMessage::FriendRemove { .. }
        | ClientMessage::RequestFriendsOnline
        | ClientMessage::RequestPartyPositions
        | ClientMessage::BuyItem { .. }
        | ClientMessage::SellItem { .. }
        | ClientMessage::BuybackItem { .. }
        | ClientMessage::BuyItems { .. }
        | ClientMessage::SellItems { .. }
        | ClientMessage::BuybackItems { .. }
        | ClientMessage::OfferDeal { .. }
        | ClientMessage::OpenTrade { .. }
        | ClientMessage::DeclineTrade { .. }) => {
            Box::pin(handle_social_and_trade_message(
                msg,
                game_state,
                auth_service,
                state,
            ))
            .await;
        }
    }

    Ok(vec![])
}

fn log_env_report(state: &mut ConnectionState, r: &onlinerpg_shared::messages::ClientEnvReport) {
    if state.env_reported {
        return;
    }
    state.env_reported = true;
    let account = state.account_name.as_deref().unwrap_or("<unauth>");
    let character = state.character_name.as_deref().unwrap_or("<none>");
    fn clamp(s: &str, max: usize) -> &str {
        s.char_indices().nth(max).map_or(s, |(i, _)| &s[..i])
    }
    info!(
        target: "env_report",
        "account='{account}' character='{character}' backend={} gpu={}/{}/{} desc='{}' quality={}({}) aa={} \
         pr={:.2} dpr={:.2} viewport={}x{} screen={}x{} ua='{}'",
        clamp(&r.backend, 16),
        clamp(&r.gpu_vendor, 64),
        clamp(&r.gpu_architecture, 64),
        clamp(&r.gpu_device, 64),
        clamp(&r.gpu_description, 128),
        clamp(&r.quality, 16),
        clamp(&r.render_budget, 16),
        r.antialias,
        r.pixel_ratio,
        r.device_pixel_ratio,
        r.viewport_w,
        r.viewport_h,
        r.screen_w,
        r.screen_h,
        clamp(&r.user_agent, 256),
    );
}

async fn handle_account_message(
    client_msg: ClientMessage,
    game_state: &Arc<GameState>,
    auth_service: &Arc<AuthService>,
    auth_ctx: &Arc<AuthContext>,
    state: &mut ConnectionState,
) -> Vec<ServerMessage> {
    match client_msg {
        ClientMessage::Authenticate { google_id_token } => {
            account::authenticate(game_state, auth_service, auth_ctx, state, google_id_token).await
        }

        ClientMessage::WatchAccount { google_id_token } => {
            account::watch_account(game_state, auth_service, auth_ctx, state, google_id_token).await
        }

        ClientMessage::WatchPlaying => {
            account::watch_playing(game_state, auth_service, state).await
        }

        ClientMessage::AuthenticateNpc {
            account_name,
            npc_token,
        } => {
            account::authenticate_npc(
                game_state,
                auth_service,
                auth_ctx,
                state,
                account_name,
                npc_token,
            )
            .await
        }

        ClientMessage::CreateCharacter {
            character_name,
            character_class,
            gender,
            appearance,
        } => {
            account::create_character(
                game_state,
                auth_service,
                state,
                character_name,
                character_class,
                gender,
                appearance,
            )
            .await
        }

        ClientMessage::DeleteCharacter {
            character_id,
            confirm_name,
        } => {
            account::request_character_deletion(
                game_state,
                auth_service,
                state,
                character_id,
                Some(&confirm_name),
            )
            .await
        }

        ClientMessage::CancelCharacterDeletion { character_id } => {
            account::request_character_deletion(game_state, auth_service, state, character_id, None)
                .await
        }

        ClientMessage::RenameCharacter {
            character_id,
            new_name,
        } => {
            account::rename_character(game_state, auth_service, state, character_id, new_name).await
        }

        ClientMessage::EnterGame { character_id } => {
            entry::enter_game(game_state, auth_service, state, character_id).await
        }

        other => {
            debug_assert!(
                false,
                "unrouted message in handle_account_message: {other:?}"
            );
            error!("unrouted message in handle_account_message: {other:?}");
            vec![]
        }
    }
}

async fn handle_combat_move_message(
    client_msg: ClientMessage,
    game_state: &Arc<GameState>,
    auth_service: &Arc<AuthService>,
    state: &mut ConnectionState,
) {
    match client_msg {
        ClientMessage::PlayerMoveGoal {
            request_id,
            x,
            z,
            y,
            sprinting,
            stop_at_entrance,
            client_position,
            chase_monster_id,
            stop_range,
        } => {
            if let Some(id) = state.player_id {
                let goal = MoveGoal {
                    request_id,
                    x,
                    z,
                    y,
                    sprinting,
                    stop_at_entrance,
                    chase_monster_id,
                    stop_range,
                };
                game_state
                    .request_move_goal_to(id, goal, client_position)
                    .await;
            }
        }
        ClientMessage::PlayerMoveStop { request_id } => {
            if let Some(id) = state.player_id {
                game_state.stop_move_goal(id, request_id).await;
            }
        }
        ClientMessage::PlayerMoveDirection {
            request_id,
            rotation,
            forward,
            turn,
            sprinting,
        } => {
            if let Some(id) = state.player_id {
                game_state
                    .request_move_direction(id, request_id, rotation, forward, turn, sprinting)
                    .await;
            }
        }
        ClientMessage::PlayerFace { rotation } => {
            if let Some(id) = state.player_id {
                game_state.face_player(id, rotation).await;
            }
        }

        ClientMessage::ResyncWorld => {
            if let Some(id) = &state.player_id {
                game_state.reset_world_view(id).await;
            }
        }
        ClientMessage::WorldReady => {
            if let Some(id) = &state.require_in_game("world ready") {
                if std::mem::take(&mut state.awaiting_world_ready) {
                    game_state.mark_world_ready(id).await;
                }
            }
        }

        ClientMessage::ChatMessage { message } => {
            if let Some(id) = &state.require_in_game("chat message") {
                game_state
                    .send_chat_message(id, message, auth_service)
                    .await;
            }
        }

        ClientMessage::UseAbility {
            ability,
            monster_id,
            target_player_id,
        } => {
            if let Some(id) = state.require_in_game("attack") {
                let game = Arc::clone(game_state);
                let auth = Arc::clone(auth_service);
                let cast = async move {
                    game.use_targeted_ability(
                        &id,
                        ability,
                        monster_id.as_deref(),
                        target_player_id,
                        Some(&auth),
                    )
                    .await;
                };
                if ability == AbilityId::DaggerDoubleSlash {
                    tokio::spawn(cast);
                } else {
                    cast.await;
                }
            }
        }
        ClientMessage::PlayerAttack { monster_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .player_attack(id, monster_id, Some(auth_service))
                    .await;
            }
        }

        ClientMessage::StartPlayerAttack {
            monster_id,
            dagger_skill,
            request_id,
        } => {
            if let Some(id) = state.require_in_game("attack") {
                game_state
                    .start_player_attack(
                        id,
                        monster_id,
                        dagger_skill,
                        request_id,
                        Some(Arc::clone(auth_service)),
                    )
                    .await;
            }
        }
        ClientMessage::StopPlayerAttack { request_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .stop_player_attack_request(id, Some(request_id))
                    .await;
            }
        }
        ClientMessage::SetPlayerAttackSkill {
            request_id,
            dagger_skill,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .set_player_attack_skill(id, request_id, dagger_skill)
                    .await;
            }
        }

        ClientMessage::FishingCast { position } => {
            if let Some(id) = &state.require_in_game("fishing cast") {
                game_state.start_fishing(id, position).await;
            }
        }

        ClientMessage::FishingRespond { action } => {
            if let Some(id) = &state.require_in_game("fishing response") {
                game_state.respond_fishing(id, action).await;
            }
        }

        ClientMessage::FishingStop => {
            if let Some(id) = &state.require_in_game("fishing stop") {
                game_state.stop_fishing(id).await;
            }
        }

        ClientMessage::RequestRespawn { place } => {
            if let Some(id) = &state.require_in_game("respawn request") {
                game_state.respawn_player_at(id, place, auth_service).await;
            }
        }

        ClientMessage::RequestRespawnOptions => {
            if let Some(id) = &state.require_in_game("respawn options") {
                game_state.send_respawn_options(id, auth_service).await;
            }
        }

        ClientMessage::SetShelterAccess {
            furniture_id,
            access,
        } => {
            if let Some(id) = &state.require_in_game("shelter access") {
                game_state
                    .set_shelter_access(id, furniture_id, access, auth_service)
                    .await;
            }
        }

        other => {
            debug_assert!(
                false,
                "unrouted message in handle_combat_move_message: {other:?}"
            );
            error!("unrouted message in handle_combat_move_message: {other:?}");
        }
    }
}

async fn handle_dungeon_and_interaction_message(
    client_msg: ClientMessage,
    game_state: &Arc<GameState>,
    auth_service: &Arc<AuthService>,
    state: &mut ConnectionState,
) {
    match client_msg {
        ClientMessage::OpenDungeonChest { entrance_id } => {
            if let Some(id) = &state.require_in_game("chest open") {
                game_state
                    .open_dungeon_chest(id, &entrance_id, auth_service)
                    .await;
            }
        }

        ClientMessage::BreakDungeonProp {
            entrance_id,
            depth,
            prop_id,
        } => {
            if let Some(id) = &state.require_in_game("prop break") {
                game_state
                    .break_dungeon_prop(id, &entrance_id, depth, prop_id)
                    .await;
            }
        }

        ClientMessage::MineDungeonProp {
            entrance_id,
            depth,
            prop_id,
        } => {
            if let Some(id) = &state.require_in_game("mining") {
                game_state
                    .start_mining(id, &entrance_id, depth, prop_id)
                    .await;
            }
        }

        ClientMessage::PushDungeonCart {
            entrance_id,
            depth,
            prop_id,
        } => {
            if let Some(id) = &state.require_in_game("cart push") {
                game_state
                    .push_dungeon_cart(id, &entrance_id, depth, prop_id, Some(auth_service))
                    .await;
            }
        }

        ClientMessage::PullDungeonLift { entrance_id, depth } => {
            if let Some(id) = &state.require_in_game("lift pull") {
                game_state.pull_dungeon_lift(id, &entrance_id, depth).await;
            }
        }

        ClientMessage::UseDungeonCrystal { entrance_id, depth } => {
            if let Some(id) = &state.require_in_game("crystal use") {
                game_state
                    .use_dungeon_crystal(id, &entrance_id, depth)
                    .await;
            }
        }

        ClientMessage::OpenDungeonProp {
            entrance_id,
            depth,
            prop_id,
        } => {
            if let Some(id) = &state.require_in_game("prop open") {
                game_state
                    .open_dungeon_prop(id, &entrance_id, depth, prop_id)
                    .await;
            }
        }

        ClientMessage::DebugTeleport { position } => {
            if let Some(id) = &state.player_id {
                game_state.debug_teleport_player(id, position).await;
            }
        }

        ClientMessage::DebugDropItem { item_def_id } => {
            if let Some(id) = &state.require_in_game("debug drop") {
                game_state.debug_drop_item(id, &item_def_id).await;
            }
        }

        ClientMessage::DebugSetTime { hour, minute } => {
            if state.require_in_game("debug set time").is_some() {
                let datetime = game_state.debug_set_time(hour, minute);
                game_state.refresh_seasonal_props().await;
                info!("Debug time jump to {}", datetime);
            }
        }

        ClientMessage::DebugResetDungeonProps { entrance_id } => {
            if state.require_in_game("debug dungeon prop reset").is_some() {
                game_state.debug_reset_dungeon_props(&entrance_id).await;
            }
        }

        ClientMessage::DebugPreviewUi { name } => {
            if let Some(id) = &state.require_in_game("debug preview ui") {
                game_state
                    .send_direct_message(id, ServerMessage::DebugPreviewUi { name })
                    .await;
            }
        }

        ClientMessage::QuerySeasonalEvents => {
            if let Some(id) = &state.require_in_game("seasonal events") {
                game_state
                    .send_direct_message(id, game_state.seasonal_events_message(None))
                    .await;
            }
        }

        ClientMessage::SetSeasonalEvent { event, schedule } => {
            if let Some(id) = &state.require_in_game("seasonal event schedule") {
                let error = game_state
                    .set_seasonal_schedule(id, &event, schedule, auth_service)
                    .await
                    .err();
                game_state
                    .send_direct_message(id, game_state.seasonal_events_message(error))
                    .await;
            }
        }

        ClientMessage::InteractObject {
            object_type,
            object_id,
        } => {
            if let Some(id) = &state.require_in_game("interact object") {
                game_state
                    .set_player_interaction(id, Some(object_type), Some(object_id))
                    .await;
            }
        }

        ClientMessage::OpenNoticeBoard { board } => {
            if let Some(id) = &state.require_in_game("open notice board") {
                game_state.open_notice_board(id, board, auth_service).await;
            }
        }

        ClientMessage::ReadNoticePost { board, post_id } => {
            if let Some(id) = &state.require_in_game("read notice post") {
                game_state
                    .read_notice_post(id, board, post_id, auth_service)
                    .await;
            }
        }

        ClientMessage::WriteNoticePost {
            board,
            title,
            body,
            image,
            position,
        } => {
            if let Some(id) = &state.require_in_game("write notice post") {
                game_state
                    .write_notice_post(
                        id,
                        board,
                        &title,
                        &body,
                        image.as_deref(),
                        position,
                        auth_service,
                    )
                    .await;
            }
        }

        ClientMessage::PeekNoticeBoard { board } => {
            if let Some(id) = &state.require_in_game("peek notice board") {
                game_state.peek_notice_board(id, board, auth_service).await;
            }
        }

        ClientMessage::OpenMailbox { mailbox } => {
            if let Some(id) = &state.require_in_game("open mailbox") {
                game_state.open_mailbox(id, mailbox, auth_service).await;
            }
        }

        ClientMessage::ReadMail { mailbox, letter_id } => {
            if let Some(id) = &state.require_in_game("read mail") {
                game_state
                    .read_mail(id, mailbox, letter_id, auth_service)
                    .await;
            }
        }

        ClientMessage::SendMail {
            mailbox,
            recipient,
            body,
        } => {
            if let Some(id) = &state.require_in_game("send mail") {
                game_state
                    .send_mail(id, mailbox, &recipient, &body, auth_service)
                    .await;
            }
        }

        ClientMessage::DeleteMail { mailbox, letter_id } => {
            if let Some(id) = &state.require_in_game("delete mail") {
                game_state
                    .delete_mail(id, mailbox, letter_id, auth_service)
                    .await;
            }
        }

        ClientMessage::TakeDownNotices { object_id } => {
            if let Some(id) = &state.require_in_game("take down notices") {
                game_state
                    .take_down_notices(id, object_id, auth_service)
                    .await;
            }
        }

        ClientMessage::WriteNoticeComment {
            board,
            post_id,
            body,
        } => {
            if let Some(id) = &state.require_in_game("write notice comment") {
                game_state
                    .write_notice_comment(id, board, post_id, &body, auth_service)
                    .await;
            }
        }

        ClientMessage::RemoveNoticePost { board, post_id } => {
            if let Some(id) = &state.require_in_game("remove notice post") {
                game_state
                    .remove_notice_post(id, board, post_id, auth_service)
                    .await;
            }
        }

        ClientMessage::InspectAltar { object_id } => {
            if let Some(id) = &state.require_in_game("inspect altar") {
                game_state.inspect_altar(id, object_id).await;
            }
        }

        ClientMessage::OfferAtAltar { object_id } => {
            if let Some(id) = &state.require_in_game("offer at altar") {
                game_state.offer_at_altar(id, object_id).await;
            }
        }

        ClientMessage::StartInstrument => {
            if let Some(id) = state.require_in_game("instrument start") {
                game_state.start_live_instrument(&id).await;
            }
        }

        ClientMessage::InstrumentNotes { events } => {
            if let Some(id) = state.require_in_game("instrument notes") {
                if state.instrument_batch_limiter.allow() {
                    game_state.play_live_instrument_notes(&id, events).await;
                }
            }
        }

        ClientMessage::StopInteraction => {
            if let Some(id) = &state.require_in_game("stop interaction") {
                game_state.set_player_interaction(id, None, None).await;
            }
        }

        ClientMessage::JoinDance { target_id } => {
            if let Some(id) = &state.require_in_game("join dance") {
                game_state.join_dance(id, &target_id).await;
            }
        }

        other => {
            debug_assert!(
                false,
                "unrouted message in handle_dungeon_and_interaction_message: {other:?}"
            );
            error!("unrouted message in handle_dungeon_and_interaction_message: {other:?}");
        }
    }
}

async fn handle_item_and_duty_message(
    client_msg: ClientMessage,
    game_state: &Arc<GameState>,
    auth_service: &Arc<AuthService>,
    state: &mut ConnectionState,
) {
    match client_msg {
        ClientMessage::PlaceHouse {
            instance_id,
            origin,
            quarter_turns,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .place_house(id, instance_id, origin, quarter_turns, auth_service)
                    .await;
            }
        }

        ClientMessage::RemoveHouse { house_id } => {
            if let Some(id) = &state.player_id {
                game_state.demolish_house(id, house_id, auth_service).await;
            }
        }

        ClientMessage::ToggleDoor { door } => {
            if let Some(id) = &state.require_in_game("toggle door") {
                game_state.toggle_door(id, &door).await;
            }
        }

        ClientMessage::SelectAmmo { item_def_id } => {
            if let Some(id) = &state.player_id {
                game_state.select_ammo(id, item_def_id).await;
            }
        }
        ClientMessage::EquipItem { instance_id } => {
            if let Some(id) = &state.player_id {
                game_state.equip_item(id, instance_id).await;
            }
        }

        ClientMessage::UnequipItem { slot } => {
            if let Some(id) = &state.player_id {
                game_state.unequip_item(id, slot).await;
            }
        }

        ClientMessage::SetItemLocked {
            instance_id,
            locked,
        } => {
            if let Some(id) = &state.player_id {
                game_state.set_item_locked(id, instance_id, locked).await;
            }
        }

        ClientMessage::DropItems { items } => {
            if let Some(id) = &state.player_id {
                game_state.drop_items(id, items).await;
            }
        }

        ClientMessage::OpenBundle { bundle_id } => {
            if let Some(id) = &state.player_id {
                game_state.open_bundle(id, bundle_id).await;
            }
        }
        ClientMessage::CloseBundle { bundle_id } => {
            if let Some(id) = &state.player_id {
                game_state.close_bundle(id, Some(bundle_id)).await;
            }
        }
        ClientMessage::TakeFromBundle {
            bundle_id,
            version,
            items,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .take_from_bundle(id, bundle_id, version, items)
                    .await;
            }
        }
        ClientMessage::PickupStarted => {
            if let Some(id) = &state.player_id {
                game_state.broadcast_pickup_animation(id).await;
            }
        }

        ClientMessage::PickupItem { instance_id } => {
            if let Some(id) = &state.player_id {
                game_state.pickup_item(id, instance_id).await;
            }
        }

        ClientMessage::PickupNearbyItems => {
            if let Some(id) = &state.player_id {
                game_state.pickup_nearby_items(id).await;
            }
        }

        ClientMessage::UseItem { instance_id } => {
            if let Some(id) = &state.player_id {
                if game_state.teleports_on_use(id, instance_id).await {
                    let (id, auth_service) = (*id, Arc::clone(auth_service));
                    game_state.depart_then(id, move |game| async move {
                        if AuthenticatedUseAction::returns_to_estate(
                            game.authenticated_use_action(&id, instance_id).await,
                        ) {
                            game.use_estate_return_scroll(&id, instance_id, &auth_service)
                                .await;
                        } else {
                            game.use_item(&id, instance_id).await;
                        }
                    });
                    return;
                }
                match game_state.authenticated_use_action(id, instance_id).await {
                    Some(
                        AuthenticatedUseAction::EstateReturn
                        | AuthenticatedUseAction::FamilyReturn
                        | AuthenticatedUseAction::MaidReturn,
                    ) => {
                        game_state
                            .use_estate_return_scroll(id, instance_id, auth_service)
                            .await;
                    }
                    Some(AuthenticatedUseAction::EstateStorage) => {
                        game_state
                            .try_start_estate_chest_mode(id, instance_id, auth_service)
                            .await;
                    }
                    Some(AuthenticatedUseAction::EstateFence) => {
                        game_state
                            .try_start_fence_mode(id, instance_id, auth_service)
                            .await;
                    }
                    Some(AuthenticatedUseAction::LandClaim) => {
                        game_state
                            .try_preview_land_claim(id, instance_id, auth_service)
                            .await;
                    }
                    Some(AuthenticatedUseAction::EstateDefense) => {
                        game_state
                            .blow_war_horn(id, instance_id, auth_service)
                            .await;
                    }
                    None => {
                        if !game_state
                            .try_start_house_placement(id, instance_id, auth_service)
                            .await
                            && !game_state
                                .try_use_landscaping_item(
                                    id,
                                    instance_id,
                                    auth_service,
                                    state.is_admin,
                                )
                                .await
                        {
                            game_state.use_item(id, instance_id).await;
                        }
                    }
                }
            }
        }

        ClientMessage::DyeCape { instance_id, color } => {
            if let Some(id) = &state.player_id {
                game_state.dye_cape(id, instance_id, &color).await;
            }
        }

        ClientMessage::UseLandDocument {
            instance_id,
            tile_x,
            tile_z,
            quadrant,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .claim_land(id, instance_id, (tile_x, tile_z, quadrant), auth_service)
                    .await;
            }
        }
        ClientMessage::EditFence { edge, place } => {
            if let Some(id) = &state.player_id {
                game_state
                    .edit_fence(id, edge, place, auth_service, state.is_admin)
                    .await;
            }
        }
        ClientMessage::PatrolSweep { patrol_id } => {
            if let Some(id) = &state.player_id {
                game_state.patrol_sweep(id, patrol_id, auth_service).await;
            }
        }
        ClientMessage::PatrolScout => {
            if let Some(id) = &state.player_id {
                game_state.patrol_scout(id).await;
            }
        }
        ClientMessage::PatrolStrike => {
            if let Some(id) = &state.player_id {
                game_state.patrol_strike(id).await;
            }
        }
        ClientMessage::PatrolShovel => {
            if let Some(id) = &state.player_id {
                game_state.patrol_shovel(id).await;
            }
        }
        ClientMessage::PatrolBreakOut { recall } => {
            if let Some(id) = &state.player_id {
                game_state.patrol_break_out(id, recall, auth_service).await;
            }
        }
        ClientMessage::ImpoundQuery { npc_player_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .impound_action(id, &npc_player_id, false, auth_service)
                    .await;
            }
        }
        ClientMessage::OfferImpound { target_player_id } => {
            if let Some(id) = &state.player_id {
                game_state.offer_impound(id, &target_player_id).await;
            }
        }
        ClientMessage::PatrolRollCall { muster, patrol_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .patrol_roll_call(id, muster, patrol_id, auth_service)
                    .await;
            }
        }
        ClientMessage::WatchShiftAccept {
            npc_player_id,
            sergeant,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .watch_shift_accept(id, &npc_player_id, &sergeant, auth_service)
                    .await;
            }
        }
        ClientMessage::WatchRackUse { object_id } => {
            if let Some(id) = &state.player_id {
                game_state.watch_rack_use(id, object_id, auth_service).await;
            }
        }
        ClientMessage::WatchRackOpen { object_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .watch_rack_open(id, object_id, auth_service)
                    .await;
            }
        }
        ClientMessage::WatchRackMove {
            object_id,
            item_def_id,
            take,
            equip,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .watch_rack_move(id, object_id, &item_def_id, take, equip, auth_service)
                    .await;
            }
        }
        ClientMessage::WatchRackSettle { object_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .watch_rack_settle(id, object_id, auth_service)
                    .await;
            }
        }
        ClientMessage::OfferMaidDesk { target_player_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .offer_maid_desk(id, &target_player_id, auth_service)
                    .await;
            }
        }
        ClientMessage::OrderInnMeal {
            npc_player_id,
            item_def_id,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .order_inn_meal(id, &npc_player_id, &item_def_id)
                    .await;
            }
        }
        ClientMessage::DeliverInnMeal { guest_id, order_id } => {
            if let Some(id) = &state.player_id {
                game_state.deliver_inn_meal(id, guest_id, order_id).await;
            }
        }
        ClientMessage::ViewInnBill { npc_player_id } => {
            if let Some(id) = &state.player_id {
                game_state.view_inn_bill(id, &npc_player_id).await;
            }
        }
        ClientMessage::PayInnBill { npc_player_id } => {
            if let Some(id) = &state.player_id {
                game_state.pay_inn_bill(id, &npc_player_id).await;
            }
        }
        ClientMessage::MaidDeskVisit { npc_player_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .maid_desk_visit(id, &npc_player_id, auth_service)
                    .await;
            }
        }
        ClientMessage::MaidApply {
            npc_player_id,
            intro,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .maid_apply(id, &npc_player_id, &intro, auth_service)
                    .await;
            }
        }
        ClientMessage::MaidWithdraw => {
            if let Some(id) = &state.player_id {
                game_state.maid_withdraw(id, auth_service).await;
            }
        }
        ClientMessage::MaidOffer {
            npc_player_id,
            maid_character_id,
            shift,
            days,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .maid_offer(
                        id,
                        &npc_player_id,
                        maid_character_id,
                        shift,
                        days,
                        auth_service,
                    )
                    .await;
            }
        }
        ClientMessage::MaidOfferRespond {
            npc_player_id,
            offer_id,
            accept,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .maid_offer_respond(id, &npc_player_id, offer_id, accept, auth_service)
                    .await;
            }
        }
        ClientMessage::MaidEndContract { contract_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .maid_end_contract(id, contract_id, auth_service)
                    .await;
            }
        }
        ClientMessage::TakeMaidSoup { furniture_id } => {
            if let Some(id) = &state.player_id {
                game_state.take_maid_soup(id, furniture_id).await;
            }
        }
        ClientMessage::MercenaryDeskVisit { npc_player_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .mercenary_desk_visit(id, &npc_player_id, auth_service)
                    .await;
            }
        }
        ClientMessage::MercenaryApply {
            npc_player_id,
            hourly_rate,
            intro,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .mercenary_apply(id, &npc_player_id, hourly_rate, &intro, auth_service)
                    .await;
            }
        }
        ClientMessage::MercenaryWithdraw => {
            if let Some(id) = &state.player_id {
                game_state.mercenary_withdraw(id, auth_service).await;
            }
        }
        ClientMessage::MercenaryOffer {
            npc_player_id,
            mercenary_character_id,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .mercenary_offer(id, &npc_player_id, mercenary_character_id, auth_service)
                    .await;
            }
        }
        ClientMessage::MercenaryOfferRespond { offer_id, accept } => {
            if let Some(id) = &state.player_id {
                game_state
                    .mercenary_offer_respond(id, offer_id, accept, auth_service)
                    .await;
            }
        }
        ClientMessage::MercenaryEndContract { contract_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .mercenary_end_contract(id, contract_id, auth_service)
                    .await;
            }
        }
        ClientMessage::MercenarySetStance {
            contract_id,
            stance,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .mercenary_set_stance(id, contract_id, stance)
                    .await;
            }
        }
        ClientMessage::UniformWardrobeOpen { wardrobe_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .uniform_wardrobe_open(id, wardrobe_id, auth_service)
                    .await;
            }
        }
        ClientMessage::UniformWardrobeMove {
            wardrobe_id,
            item_id,
            take,
            equip,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .uniform_wardrobe_move(id, wardrobe_id, item_id, take, equip, auth_service)
                    .await;
            }
        }
        ClientMessage::UniformWardrobeUse { wardrobe_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .uniform_wardrobe_use(id, wardrobe_id, auth_service)
                    .await;
            }
        }
        ClientMessage::WatchShiftQuit => {
            if let Some(id) = &state.player_id {
                game_state.watch_shift_quit(id, auth_service).await;
            }
        }
        ClientMessage::WatchToolUse { tool } => {
            if let Some(id) = &state.player_id {
                game_state.watch_tool_use(id, tool, auth_service).await;
            }
        }
        ClientMessage::OfferWatchShift { target_player_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .watch_shift_visit(&target_player_id, id, true, auth_service)
                    .await;
            }
        }
        ClientMessage::WatchShiftVisit { npc_player_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .watch_shift_visit(id, &npc_player_id, false, auth_service)
                    .await;
            }
        }
        ClientMessage::ImpoundReclaim { npc_player_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .impound_action(id, &npc_player_id, true, auth_service)
                    .await;
            }
        }

        other => {
            debug_assert!(
                false,
                "unrouted message in handle_item_and_duty_message: {other:?}"
            );
            error!("unrouted message in handle_item_and_duty_message: {other:?}");
        }
    }
}

async fn handle_estate_and_family_message(
    client_msg: ClientMessage,
    game_state: &Arc<GameState>,
    auth_service: &Arc<AuthService>,
    state: &mut ConnectionState,
) {
    match client_msg {
        ClientMessage::SaveBookmark { name } => {
            if let Some(id) = &state.player_id {
                game_state.save_bookmark(id, name, auth_service).await;
            }
        }
        ClientMessage::RenameBookmark { id: bookmark, name } => {
            if let Some(id) = &state.player_id {
                game_state
                    .rename_bookmark(id, bookmark, name, auth_service)
                    .await;
            }
        }
        ClientMessage::DeleteBookmark { id: bookmark } => {
            if let Some(id) = &state.player_id {
                game_state.delete_bookmark(id, bookmark, auth_service).await;
            }
        }
        ClientMessage::TeleportToBookmark {
            instance_id,
            bookmark_id,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .request_bookmark_teleport(*id, instance_id, bookmark_id, auth_service)
                    .await;
            }
        }
        ClientMessage::SummonPartyMember {
            instance_id,
            member_id,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .summon_party_member(id, instance_id, member_id)
                    .await;
            }
        }
        ClientMessage::AskBlessing { npc_player_id } => {
            if let Some(id) = &state.player_id {
                game_state.ask_blessing(id, &npc_player_id).await;
            }
        }
        ClientMessage::BlessScrolls {
            npc_player_id,
            quantity,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .bless_scrolls(id, &npc_player_id, quantity, auth_service)
                    .await;
            }
        }
        ClientMessage::ChangeAppearance {
            npc_player_id,
            appearance,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .change_appearance(id, &npc_player_id, appearance, auth_service)
                    .await;
            }
        }
        ClientMessage::OpenPawnshop { npc_player_id } => {
            if let Some(id) = &pawnshop_visitor(state, game_state).await {
                game_state
                    .open_pawnshop(id, &npc_player_id, auth_service)
                    .await;
            }
        }
        ClientMessage::BrowsePawnshop {
            npc_player_id,
            item_def_ids,
            sort,
            page,
        } => {
            if let Some(id) = &pawnshop_visitor(state, game_state).await {
                game_state
                    .browse_pawnshop(id, &npc_player_id, item_def_ids, sort, page, auth_service)
                    .await;
            }
        }
        ClientMessage::ListPawnItem {
            npc_player_id,
            instance_id,
            quantity,
            price,
        } => {
            if let Some(id) = &pawnshop_visitor(state, game_state).await {
                game_state
                    .list_pawn_item(
                        id,
                        &npc_player_id,
                        instance_id,
                        quantity,
                        price,
                        auth_service,
                    )
                    .await;
            }
        }
        ClientMessage::BuyPawnItem {
            npc_player_id,
            listing_id,
            price,
        } => {
            if let Some(id) = &pawnshop_visitor(state, game_state).await {
                game_state
                    .buy_pawn_item(id, &npc_player_id, listing_id, price, auth_service)
                    .await;
            }
        }
        ClientMessage::WithdrawPawnItem {
            npc_player_id,
            listing_id,
        } => {
            if let Some(id) = &pawnshop_visitor(state, game_state).await {
                game_state
                    .withdraw_pawn_item(id, &npc_player_id, listing_id, auth_service)
                    .await;
            }
        }
        ClientMessage::CollectPawnProceeds { npc_player_id } => {
            if let Some(id) = &pawnshop_visitor(state, game_state).await {
                game_state
                    .collect_pawn_proceeds(id, &npc_player_id, auth_service)
                    .await;
            }
        }
        ClientMessage::StartLandscapingMode { tool } => {
            if let Some(id) = &state.player_id {
                game_state
                    .start_landscaping_mode(id, auth_service, tool, state.is_admin)
                    .await;
            }
        }
        ClientMessage::SelectFurnitureDisplay { display_id } => {
            let tip = SHOP
                .products
                .iter()
                .find(|product| product.display_ids.contains(&display_id))
                .and_then(|product| FurnitureTip::for_item(&product.item_def_id));
            if let (Some(id), Some(tip)) = (state.player_id, tip) {
                if state.furniture_tip_due(tip)
                    && game_state.notify_furniture_selection(&id, display_id).await
                {
                    state.last_furniture_tip.insert(tip, Instant::now());
                }
            }
        }
        ClientMessage::CheckoutFurniture {
            items,
            expected_gold,
            expected_total,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .checkout_furniture(id, items, expected_gold, expected_total, auth_service)
                    .await;
            }
        }
        ClientMessage::SetEstateFurnitureText { furniture_id, text } => {
            if let Some(id) = &state.player_id {
                game_state
                    .set_estate_furniture_text(id, furniture_id, text, auth_service)
                    .await;
            }
        }
        ClientMessage::PlaceEstateChest {
            instance_id,
            position,
            rotation_deg,
            floor_level,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .place_estate_chest(
                        id,
                        instance_id,
                        position,
                        rotation_deg,
                        floor_level,
                        auth_service,
                    )
                    .await;
            }
        }
        ClientMessage::EditLandscape { stroke } => {
            if let Some(id) = &state.player_id {
                game_state
                    .edit_landscape(id, stroke, auth_service, state.is_admin)
                    .await;
            }
        }
        ClientMessage::OpenEstateChest { chest_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .open_estate_chest(id, chest_id, auth_service)
                    .await;
            }
        }
        ClientMessage::StartEstateFurnitureMove { furniture_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .start_estate_furniture_move(id, furniture_id, auth_service)
                    .await;
            }
        }
        ClientMessage::MoveEstateFurniture {
            furniture_id,
            expected_revision,
            position,
            rotation_deg,
            floor_level,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .move_estate_furniture(
                        id,
                        EstateFurnitureMove {
                            furniture_id,
                            expected_revision,
                            position,
                            rotation_deg,
                            floor_level,
                        },
                        auth_service,
                    )
                    .await;
            }
        }
        ClientMessage::TransferEstateItems {
            chest_id,
            deposits,
            withdrawals,
            expected_revision,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .transfer_estate_items(
                        id,
                        chest_id,
                        deposits,
                        withdrawals,
                        expected_revision,
                        auth_service,
                    )
                    .await;
            }
        }
        ClientMessage::ViewEstateTrophy { item_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .view_estate_trophy(id, item_id, auth_service)
                    .await;
            }
        }
        ClientMessage::RecoverEstateChest { chest_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .recover_estate_chest(id, chest_id, auth_service)
                    .await;
            }
        }

        ClientMessage::LandAccount { merchant_player_id } => {
            if let Some(id) = &state.player_id {
                game_state
                    .land_account_action(id, &merchant_player_id, None, auth_service)
                    .await;
            }
        }
        ClientMessage::LandDeposit {
            merchant_player_id,
            amount,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .land_account_action(
                        id,
                        &merchant_player_id,
                        Some((amount, true)),
                        auth_service,
                    )
                    .await;
            }
        }
        ClientMessage::LandWithdraw {
            merchant_player_id,
            amount,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .land_account_action(
                        id,
                        &merchant_player_id,
                        Some((amount, false)),
                        auth_service,
                    )
                    .await;
            }
        }

        ClientMessage::ApplyCapeTexture {
            instance_id,
            texture,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .apply_cape_texture(id, instance_id, &texture)
                    .await;
            }
        }

        ClientMessage::ReportCapeTexture { player_id } => {
            if let Some(id) = &state.player_id {
                game_state.report_cape_texture(id, &player_id).await;
            }
        }

        ClientMessage::TipHat {
            hat_id,
            amount,
            song,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .tip_hat_tip(id, hat_id, amount, song.as_deref())
                    .await;
            }
        }

        ClientMessage::ServeMeal {
            seat_object_id,
            item_def_id,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .serve_meal(id, seat_object_id, &item_def_id)
                    .await;
            }
        }

        ClientMessage::EatMeal { meal_id } => {
            if let Some(id) = &state.player_id {
                game_state.eat_meal(id, meal_id).await;
            }
        }

        ClientMessage::ClearMeal { meal_id } => {
            if let Some(id) = &state.player_id {
                game_state.clear_meal(id, meal_id).await;
            }
        }

        ClientMessage::CreateFamily {
            merchant_player_id,
            name,
        } => {
            if let Some(id) = &state.require_in_game("found family") {
                game_state
                    .create_family(id, &merchant_player_id, &name, auth_service)
                    .await;
            }
        }

        ClientMessage::InviteToFamily { name } => {
            if let Some(id) = &state.require_in_game("invite to family") {
                game_state.invite_to_family(id, &name, auth_service).await;
            }
        }

        ClientMessage::RespondFamilyInvite { inviter_id, accept } => {
            if let Some(id) = &state.require_in_game("answer family invite") {
                game_state
                    .respond_to_family_invite(id, &inviter_id, accept, auth_service)
                    .await;
            }
        }

        ClientMessage::LeaveFamily => {
            if let Some(id) = &state.require_in_game("leave family") {
                game_state.remove_from_family(id, None, auth_service).await;
            }
        }

        ClientMessage::DissolveFamily { merchant_player_id } => {
            if let Some(id) = &state.require_in_game("dissolve family") {
                game_state
                    .dissolve_family(id, &merchant_player_id, auth_service)
                    .await;
            }
        }

        ClientMessage::KickFamilyMember { character_id } => {
            if let Some(id) = &state.require_in_game("kick family member") {
                game_state
                    .remove_from_family(id, Some(character_id), auth_service)
                    .await;
            }
        }

        ClientMessage::SetFamilyMemberRank { character_id, rank } => {
            if let Some(id) = &state.require_in_game("set family member rank") {
                game_state
                    .set_family_member_rank(id, character_id, rank, auth_service)
                    .await;
            }
        }

        ClientMessage::TransferFamilyHead { character_id } => {
            if let Some(id) = &state.require_in_game("transfer family head") {
                game_state
                    .transfer_family_head(id, character_id, auth_service)
                    .await;
            }
        }

        ClientMessage::ClaimFamilyHead => {
            if let Some(id) = &state.require_in_game("claim family head") {
                game_state.claim_family_head(id, auth_service).await;
            }
        }

        ClientMessage::SetFamilyRank {
            rank,
            label,
            permissions,
        } => {
            if let Some(id) = &state.require_in_game("set family rank") {
                game_state
                    .set_family_rank(id, rank, label, permissions, auth_service)
                    .await;
            }
        }

        ClientMessage::RenameFamily {
            merchant_player_id,
            name,
        } => {
            if let Some(id) = &state.require_in_game("rename family") {
                game_state
                    .rename_family(id, &merchant_player_id, &name, auth_service)
                    .await;
            }
        }

        ClientMessage::AttachEstateToFamily { attach } => {
            if let Some(id) = &state.require_in_game("attach estate to family") {
                game_state
                    .attach_estate_to_family(id, attach, auth_service)
                    .await;
            }
        }

        ClientMessage::DepositFamilyEstate { estate_id, amount } => {
            if let Some(id) = &state.require_in_game("pay family estate taxes") {
                game_state
                    .deposit_family_estate(id, estate_id, amount, auth_service)
                    .await;
            }
        }

        ClientMessage::SetActiveTitle { title } => {
            if let Some(id) = &state.player_id {
                game_state
                    .set_active_title(id, title, Some(auth_service))
                    .await;
            }
        }

        other => {
            debug_assert!(
                false,
                "unrouted message in handle_estate_and_family_message: {other:?}"
            );
            error!("unrouted message in handle_estate_and_family_message: {other:?}");
        }
    }
}

async fn handle_social_and_trade_message(
    client_msg: ClientMessage,
    game_state: &Arc<GameState>,
    auth_service: &Arc<AuthService>,
    state: &mut ConnectionState,
) {
    match client_msg {
        ClientMessage::OpenShop { merchant_player_id } => {
            if let Some(id) = &state.player_id {
                game_state.open_shop(id, &merchant_player_id, true).await;
            }
        }

        ClientMessage::CloseShop { merchant_player_id } => {
            if let Some(id) = &state.player_id {
                game_state.close_shop(id, &merchant_player_id).await;
            }
        }

        ClientMessage::PartyInvite { target_name } => {
            if let Some(id) = &state.player_id {
                game_state.invite_to_party(id, &target_name).await;
            }
        }

        ClientMessage::PartyRespond { inviter_id, accept } => {
            if let Some(id) = &state.player_id {
                game_state
                    .respond_to_party_invite(id, &inviter_id, accept)
                    .await;
            }
        }

        ClientMessage::PlayerTradeRequest { target_name } => {
            if let Some(id) = &state.player_id {
                game_state.request_player_trade(id, &target_name).await;
            }
        }

        ClientMessage::OpenStall { stall_id } => {
            if let Some(id) = &state.player_id {
                game_state.open_stall(id, stall_id).await;
            }
        }

        ClientMessage::CloseStall => {
            if let Some(id) = &state.player_id {
                game_state.close_stall(id).await;
            }
        }

        ClientMessage::SetStallSign { sign } => {
            if let Some(id) = &state.player_id {
                game_state.set_stall_sign(id, sign).await;
            }
        }

        ClientMessage::ListStallItem {
            instance_id,
            quantity,
            unit_price,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .list_stall_item(id, instance_id, quantity, unit_price)
                    .await;
            }
        }

        ClientMessage::UnlistStallItem { instance_id } => {
            if let Some(id) = &state.player_id {
                game_state.unlist_stall_item(id, instance_id).await;
            }
        }

        ClientMessage::BuyFromStall { stall_id, lines } => {
            if let Some(id) = &state.player_id {
                game_state
                    .buy_from_stall(id, stall_id, lines, auth_service)
                    .await;
            }
        }

        ClientMessage::SetStallBuyOrder {
            item_def_id,
            quantity,
            enchant,
            unit_price,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .set_stall_buy_order(id, item_def_id, quantity, enchant, unit_price)
                    .await;
            }
        }

        ClientMessage::RemoveStallBuyOrder { order_id } => {
            if let Some(id) = &state.player_id {
                game_state.remove_stall_buy_order(id, order_id).await;
            }
        }

        ClientMessage::SellToStall {
            stall_id,
            order_id,
            instance_id,
            quantity,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .sell_to_stall(id, stall_id, order_id, instance_id, quantity, auth_service)
                    .await;
            }
        }

        ClientMessage::PlayerTradeRespond {
            requester_id,
            accept,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .respond_player_trade(id, &requester_id, accept)
                    .await;
            }
        }

        ClientMessage::PlayerTradeSetOffer { items, copper } => {
            if let Some(id) = &state.player_id {
                game_state.set_player_trade_offer(id, items, copper).await;
            }
        }

        ClientMessage::PlayerTradeLock { revision } => {
            if let Some(id) = &state.player_id {
                game_state.lock_player_trade(id, revision).await;
            }
        }

        ClientMessage::PlayerTradeUnlock => {
            if let Some(id) = &state.player_id {
                game_state.unlock_player_trade(id).await;
            }
        }

        ClientMessage::PlayerTradeConfirm { revision } => {
            if let Some(id) = &state.player_id {
                game_state
                    .confirm_player_trade(id, revision, auth_service)
                    .await;
            }
        }

        ClientMessage::PlayerTradeCancel => {
            if let Some(id) = &state.player_id {
                game_state.cancel_player_trade(id).await;
            }
        }

        ClientMessage::PartySummonRespond { caster_id, accept } => {
            if let Some(id) = state.player_id {
                if accept {
                    game_state.depart_then(id, move |game| async move {
                        game.respond_to_party_summon(&id, &caster_id, true).await;
                    });
                } else {
                    game_state
                        .respond_to_party_summon(&id, &caster_id, false)
                        .await;
                }
            }
        }

        ClientMessage::PartyLeave => {
            if let Some(id) = &state.player_id {
                game_state.leave_party(id).await;
            }
        }

        ClientMessage::PartyKick { target_id } => {
            if let Some(id) = &state.player_id {
                game_state.kick_from_party(id, &target_id).await;
            }
        }

        ClientMessage::PartyPromote { target_id } => {
            if let Some(id) = &state.player_id {
                game_state.promote_party_leader(id, &target_id).await;
            }
        }

        ClientMessage::PartySetLoot { shared } => {
            if let Some(id) = &state.player_id {
                game_state.set_party_loot(id, Some(shared)).await;
            }
        }

        ClientMessage::SetFamilyEmblem { texture, color } => {
            if let Some(id) = &state.require_in_game("set family emblem") {
                game_state
                    .set_family_emblem(id, texture, color, auth_service)
                    .await;
            }
        }

        ClientMessage::SetFamilySeat { estate_id } => {
            if let Some(id) = &state.require_in_game("choose family seat") {
                game_state
                    .set_family_seat(id, estate_id, auth_service)
                    .await;
            }
        }

        ClientMessage::SetFamilyCapeEmblem { show } => {
            if let Some(id) = &state.require_in_game("choose family cape") {
                game_state
                    .set_family_cape_emblem(id, show, auth_service)
                    .await;
            }
        }

        ClientMessage::ProposeFamilyMerge { head_name, terms } => {
            if let Some(id) = &state.require_in_game("propose family merge") {
                game_state
                    .propose_family_merge(id, &head_name, terms, auth_service)
                    .await;
            }
        }

        ClientMessage::InspectFamilyEmblem { player_name } => {
            if let Some(id) = &state.require_in_game("inspect family emblem") {
                game_state.show_family_emblem(id, player_name).await;
            }
        }

        ClientMessage::OfferBlessing { target_player_id } => {
            if let Some(id) = &state.require_in_game("offer blessing") {
                game_state.offer_blessing(id, &target_player_id).await;
            }
        }

        ClientMessage::OfferMergerPledge { target_player_id } => {
            if let Some(id) = &state.require_in_game("offer merger pledge") {
                game_state
                    .offer_merger_pledge(id, &target_player_id, auth_service)
                    .await;
            }
        }

        ClientMessage::RespondFamilyMerge {
            proposer_id,
            accept,
        } => {
            if let Some(id) = &state.require_in_game("answer family merge") {
                game_state
                    .respond_to_family_merge(id, &proposer_id, accept, auth_service)
                    .await;
            }
        }

        ClientMessage::ConfirmFamilyMerge { accept } => {
            if let Some(id) = &state.require_in_game("confirm family merge") {
                game_state.confirm_family_merge(id, accept).await;
            }
        }

        ClientMessage::RequestFamilyStorageLog => {
            if let Some(id) = &state.player_id {
                game_state.send_family_storage_log(id, auth_service).await;
            }
        }

        ClientMessage::FamilyChat { message } => {
            if let Some(id) = &state.player_id {
                game_state.send_family_chat(id, message).await;
            }
        }

        ClientMessage::PartyChat { message } => {
            if let Some(id) = &state.player_id {
                game_state.send_party_chat(id, message).await;
            }
        }

        ClientMessage::FriendRespond {
            requester_id,
            accept,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .respond_to_friend_request(id, &requester_id, accept, auth_service)
                    .await;
            }
        }

        ClientMessage::FriendRemove { name } => {
            if let Some(id) = &state.player_id {
                game_state
                    .remove_friend_by_name(id, &name, auth_service)
                    .await;
            }
        }

        ClientMessage::RequestFriendsOnline => {
            if let Some(id) = state.player_id {
                if state.friends_online_poll_due() {
                    game_state.send_friends_online(&id).await;
                }
            }
        }

        ClientMessage::RequestPartyPositions => {
            if let Some(id) = state.player_id {
                if state.party_positions_poll_due() {
                    game_state.send_party_positions(&id).await;
                }
            }
        }

        ClientMessage::BuyItem {
            merchant_player_id,
            item_def_id,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .buy_item(id, &merchant_player_id, &item_def_id)
                    .await;
            }
        }

        ClientMessage::SellItem {
            merchant_player_id,
            instance_id,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .sell_item(id, &merchant_player_id, instance_id)
                    .await;
            }
        }

        ClientMessage::BuybackItem {
            merchant_player_id,
            entry_id,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .buyback_item(id, &merchant_player_id, entry_id)
                    .await;
            }
        }

        ClientMessage::BuyItems {
            merchant_player_id,
            items,
        } => {
            if let Some(id) = &state.player_id {
                game_state.buy_items(id, &merchant_player_id, items).await;
            }
        }

        ClientMessage::SellItems {
            merchant_player_id,
            items,
        } => {
            if let Some(id) = &state.player_id {
                game_state.sell_items(id, &merchant_player_id, items).await;
            }
        }

        ClientMessage::BuybackItems {
            merchant_player_id,
            entry_ids,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .buyback_items(id, &merchant_player_id, entry_ids)
                    .await;
            }
        }

        ClientMessage::OfferDeal {
            target_player_id,
            item_def_id,
            kind,
            modifier_pct,
            reason,
        } => {
            if let Some(id) = &state.player_id {
                game_state
                    .offer_deal(
                        id,
                        &target_player_id,
                        &item_def_id,
                        kind,
                        modifier_pct,
                        &reason,
                    )
                    .await;
            }
        }

        ClientMessage::OpenTrade { target_player_id } => {
            if let Some(id) = &state.player_id {
                game_state.open_trade(id, &target_player_id).await;
            }
        }

        ClientMessage::DeclineTrade { merchant_player_id } => {
            if let Some(id) = &state.player_id {
                game_state.decline_trade(id, &merchant_player_id).await;
            }
        }

        other => {
            debug_assert!(
                false,
                "unrouted message in handle_social_and_trade_message: {other:?}"
            );
            error!("unrouted message in handle_social_and_trade_message: {other:?}");
        }
    }
}

#[cfg(test)]
mod tests;
