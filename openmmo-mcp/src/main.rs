mod game;
mod server;
mod update;

use std::sync::Arc;

use rmcp::ServiceExt;

const DEFAULT_SERVER: &str = "wss://openmmo.to.nexus/ws";
const USAGE: &str = "usage: openmmo-mcp [probe [character-name]]
  no arguments  serve MCP on stdio
  probe         enter the game once, print what the character sees, and exit
environment: OPENMMO_SERVER (ws url), OPENMMO_TERRAIN (terrain directory or origin; defaults
  to the server's own),
  OPENMMO_GOOGLE_CACHE, and OPENMMO_ACCOUNT + OPENMMO_NPC_TOKEN for a dev server";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    let server = std::env::var("OPENMMO_SERVER").unwrap_or_else(|_| DEFAULT_SERVER.into());
    let terrain = std::env::var("OPENMMO_TERRAIN")
        .unwrap_or_else(|_| agent_client::ws::api_base_url(&server));
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => {
            if let Some(code) = update::hand_over() {
                std::process::exit(code);
            }
            let game = Arc::new(game::Game::new(server, &terrain));
            let service = server::Server::new(Arc::clone(&game))
                .serve(rmcp::transport::stdio())
                .await?;
            let res = tokio::select! {
                res = service.waiting() => res.map(|_| ()),
                _ = agent_client::session::wait_for_termination() => Ok(()),
            };
            game.leave().await;
            res?;
        }
        Some("probe") => {
            let game = game::Game::new(server, &terrain);
            let res = game.enter(args.get(1).map(String::as_str)).await;
            game.leave().await;
            println!("{}", res?);
        }
        Some(_) => anyhow::bail!("{USAGE}\nprotocol {}", onlinerpg_shared::PROTOCOL_VERSION),
    }
    Ok(())
}
