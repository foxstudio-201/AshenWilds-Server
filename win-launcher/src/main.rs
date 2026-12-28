#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "AshenWilds Server Launcher", version, about = "Windows desktop launcher & web panel for AshenWildsServer")]
struct Args {
    #[arg(long, default_value = "127.0.0.1")]
    bind: String,

    #[arg(long, default_value_t = 0)]
    port: u16,

    #[arg(long)]
    data_dir: Option<PathBuf>,

    #[arg(long)]
    token: Option<String>,

    #[arg(long)]
    web: bool,
}

fn default_data_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("launcher-data")))
        .unwrap_or_else(|| PathBuf::from("launcher-data"))
}

fn main() -> Result<()> {
    let args = Args::parse();
    let desktop_token = args.token.clone();
    let data_dir = args.data_dir.unwrap_or_else(default_data_dir);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let update_result = rt.block_on(core_agent::github::on_launch(&data_dir));
    let (addr, state, _server_task) = rt.block_on(async {
        let port = if args.web && args.port == 0 { 8787 } else { args.port };
        core_agent::start_agent(&args.bind, port, data_dir, args.token).await
    })?;

    rt.block_on(async {
        if let Err(e) = update_result {
            state.push_log("WARN", "update", format!("Launcher update postponed. {e}")).await;
        }
        core_agent::github::watch_updates(state.clone(), false);
    });
    let mut url = format!("http://{addr}");
    if !args.web {
        if let Some(token)=desktop_token {
            let encoded: String = token.bytes().map(|c|format!("%{c:02X}")).collect();
            url.push_str(&format!("/#token={encoded}"));
        }
    }

    if args.web {
        println!("Ashen Wilds Server Launcher (Web Mode) running at {url}");
        rt.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
            let _ = state.stop_server().await;
        });
        return Ok(());
    }

    #[cfg(windows)]
    {
        use tao::dpi::LogicalSize;
        use tao::event::{Event, WindowEvent};
        use tao::event_loop::{ControlFlow, EventLoopBuilder};
        use tao::window::WindowBuilder;
        use wry::WebViewBuilder;

        #[derive(Debug)]
        enum WinCmd {
            Minimize,
            ToggleMaximize,
            Close,
            Drag,
        }

        let event_loop = EventLoopBuilder::<WinCmd>::with_user_event().build();
        let proxy = event_loop.create_proxy();

        use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows};
        let icon = tao::window::Icon::from_resource(101, None)?;
        let window = WindowBuilder::new()
            .with_window_icon(Some(icon.clone()))
            .with_taskbar_icon(Some(icon))
            .with_title("Ashen Wilds Server")
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(1340.0, 860.0))
            .with_min_inner_size(LogicalSize::new(960.0, 640.0))
            .build(&event_loop)?;

        let _webview = WebViewBuilder::new()
            .with_background_color((7, 8, 13, 255))
            .with_url(&url)
            .with_ipc_handler(move |req| {
                let msg = req.body();
                match msg.as_str() {
                    "minimize" => {
                        let _ = proxy.send_event(WinCmd::Minimize);
                    }
                    "maximize" => {
                        let _ = proxy.send_event(WinCmd::ToggleMaximize);
                    }
                    "close" => {
                        let _ = proxy.send_event(WinCmd::Close);
                    }
                    "drag" => {
                        let _ = proxy.send_event(WinCmd::Drag);
                    }
                    _ => {}
                }
            })
            .build(&window)?;

        event_loop.run(move |event, _, control_flow| {
            *control_flow = ControlFlow::Wait;
            match event {
                Event::WindowEvent {
                    event: WindowEvent::CloseRequested,
                    ..
                } => {
                    let st = state.clone();
                    let _ = rt.block_on(async move { st.stop_server().await });
                    *control_flow = ControlFlow::Exit;
                }
                Event::UserEvent(cmd) => match cmd {
                    WinCmd::Minimize => window.set_minimized(true),
                    WinCmd::ToggleMaximize => window.set_maximized(!window.is_maximized()),
                    WinCmd::Drag => {
                        let _ = window.drag_window();
                    }
                    WinCmd::Close => {
                        let st = state.clone();
                        let _ = rt.block_on(async move { st.stop_server().await });
                        *control_flow = ControlFlow::Exit;
                    }
                },
                _ => {}
            }
        });
    }

    #[cfg(not(windows))]
    {
        println!("Ashen Wilds Server Panel running at {url}");
        rt.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
            let _ = state.stop_server().await;
        });
        Ok(())
    }
}
