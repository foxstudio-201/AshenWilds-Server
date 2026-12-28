use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "AshenWilds Web Panel",
    version,
    about = "Headless Linux/VPS Web Panel for AshenWildsServer"
)]
struct Args {
    #[arg(long, default_value = "127.0.0.1")]
    bind: String,

    #[arg(long, default_value_t = 8787)]
    port: u16,

    #[arg(long, default_value = "./panel-data")]
    data_dir: PathBuf,

    #[arg(long, env = "ASHEN_PANEL_TOKEN")]
    token: Option<String>,

    #[arg(long)]
    autostart: bool,

    #[arg(long)]
    game_ws: Option<u16>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    if args.token.as_deref().unwrap_or("").trim().is_empty() {
        anyhow::bail!("Set ASHEN_PANEL_TOKEN or --token");
    }
    if let Err(e) = core_agent::github::on_launch(&args.data_dir).await {
        eprintln!("Web panel update postponed. {e}");
    }
    let (addr, state, _task) =
        core_agent::start_agent(&args.bind, args.port, args.data_dir, args.token).await?;

    println!("Ashen Wilds Web Panel listening on http://{addr}");
    if let Some(port) = args.game_ws {
        core_agent::gateway::serve(state.clone(), port).await?;
    }
    core_agent::github::watch_updates(state.clone(), args.autostart);
    if args.autostart && std::env::var_os("ASHEN_STAY_STOPPED").is_none() {
        let app = state.clone();
        tokio::spawn(async move {
            if let Err(e) = app.start_server().await {
                app.push_log("ERROR", "startup", e.to_string()).await;
            }
        });
    }
    #[cfg(unix)]
    {
        let mut signal = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            result=tokio::signal::ctrl_c()=>result?,
            _=signal.recv()=>(),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;
    let _ = state.stop_server().await;
    Ok(())
}
