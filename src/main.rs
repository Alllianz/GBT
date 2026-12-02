use std::env;
use gbt::cli::{
    CompleteBacktestRunner, CompleteTimeframeSelector, GbtBenchmarkRunner, GbtEvolveRunner,
    InteractiveApp,
};
use gbt::live::{
    close_all_vst_positions, live_runner::LiveNetworkFilter, send_vst_test_trades_all_tfs,
    LiveRunner, ManualTrader, NetworkMode,
};
use gbt::storage::{DbConfig, DbConnection};
use gbt::threading::ThreadingConfig;

fn parse_live_flags(
    args: &[String],
    allow_tf: bool,
) -> Result<(LiveNetworkFilter, u32, Option<String>), Box<dyn std::error::Error + Send + Sync>> {
    let mut selected_filter: Option<LiveNetworkFilter> = None;
    let mut server_id_opt: Option<u32> = None;
    let mut tf_arg: Option<String> = None;
    let mut idx = 2usize;
    while idx < args.len() {
        let arg = &args[idx];
        if let Some(raw_id) = arg.strip_prefix("--server-id=") {
            let parsed = raw_id
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("Valor inválido para --server-id: {}", raw_id))?;
            if parsed == 0 {
                return Err("--server-id debe ser >= 1".into());
            }
            server_id_opt = Some(parsed);
        } else {
            match arg.as_str() {
                "--mainnet" => {
                    if let Some(prev) = selected_filter {
                        if prev != LiveNetworkFilter::MainnetOnly {
                            return Err("No puedes combinar --mainnet, --vst y --paper.".into());
                        }
                    }
                    selected_filter = Some(LiveNetworkFilter::MainnetOnly);
                }
                "--vst" => {
                    if let Some(prev) = selected_filter {
                        if prev != LiveNetworkFilter::VstOnly {
                            return Err("No puedes combinar --mainnet, --vst y --paper.".into());
                        }
                    }
                    selected_filter = Some(LiveNetworkFilter::VstOnly);
                }
                "--paper" => {
                    if let Some(prev) = selected_filter {
                        if prev != LiveNetworkFilter::Paper {
                            return Err("No puedes combinar --mainnet, --vst y --paper.".into());
                        }
                    }
                    selected_filter = Some(LiveNetworkFilter::Paper);
                }
                "--server-id" => {
                    idx += 1;
                    let raw_id = args
                        .get(idx)
                        .ok_or("Uso: --server-id <u32>")?;
                    let parsed = raw_id
                        .trim()
                        .parse::<u32>()
                        .map_err(|_| format!("Valor inválido para --server-id: {}", raw_id))?;
                    if parsed == 0 {
                        return Err("--server-id debe ser >= 1".into());
                    }
                    server_id_opt = Some(parsed);
                }
                _ if arg.starts_with('-') => {
                    return Err(format!("Flag desconocido: {}", arg).into());
                }
                _ => {
                    if !allow_tf || tf_arg.is_some() {
                        return Err(format!("Argumento inesperado: {}", arg).into());
                    }
                    tf_arg = Some(arg.clone());
                }
            }
        }
        idx += 1;
    }
    let server_id = match server_id_opt {
        Some(id) => id,
        None => match env::var("GBT_SERVER_ID") {
            Ok(val) if !val.trim().is_empty() => {
                let parsed = val
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| format!("Valor inválido para GBT_SERVER_ID: {}", val))?;
                if parsed == 0 {
                    return Err("GBT_SERVER_ID debe ser >= 1".into());
                }
                parsed
            }
            _ => 1,
        },
    };
    Ok((
        selected_filter.unwrap_or(LiveNetworkFilter::All),
        server_id,
        tf_arg,
    ))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    ThreadingConfig::initialize_global_pool(20);

    let args: Vec<String> = env::args().collect();
    let db_config = DbConfig::default();
    let mut conn = DbConnection::open(&db_config)?;

    if args.len() <= 1 {
        let mut app = InteractiveApp::new();
        app.run(&mut conn).await?;
    } else {
        match args[1].as_str() {
            "interactive" => {
                let mut app = InteractiveApp::new();
                app.run(&mut conn).await?;
            }
            "bench-gbt" => {
                let tf_str = args
                    .get(2)
                    .ok_or("Uso: bench-gbt <1D|4H|1H|15M> [--hedge] [--save-dashboard|--no-dashboard]")?;
                let mut hedge = false;
                let mut save_dashboard = true;
                for flag in &args[3..] {
                    match flag.as_str() {
                        "--hedge" => hedge = true,
                        "--save-dashboard" => save_dashboard = true,
                        "--no-dashboard" => save_dashboard = false,
                        _ => return Err(format!("Flag desconocido: {}", flag).into()),
                    }
                }
                GbtBenchmarkRunner::run(&conn, tf_str, hedge, save_dashboard)
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            }
            "bench-complete" => {
                let mut hedge = true;
                let mut save_dashboard = true;
                let mut models_arg: Option<String> = None;
                for arg in &args[2..] {
                    if let Some(list) = arg.strip_prefix("--models=") {
                        models_arg = Some(list.to_string());
                    } else {
                        match arg.as_str() {
                            "--hedge" => hedge = true,
                            "--save-dashboard" => save_dashboard = true,
                            "--no-dashboard" => save_dashboard = false,
                            _ if arg.starts_with('-') => {
                                return Err(format!("Flag desconocido: {}", arg).into());
                            }
                            _ => {
                                if models_arg.is_some() {
                                    return Err(format!("Argumento inesperado: {}", arg).into());
                                }
                                models_arg = Some(arg.clone());
                            }
                        }
                    }
                }
                let tfs = match models_arg {
                    Some(spec) => CompleteTimeframeSelector::parse_selection(&spec)
                        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?,
                    None => CompleteTimeframeSelector::prompt(),
                };
                CompleteBacktestRunner::run_with_timeframes(&conn, &tfs, hedge, save_dashboard)
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            }
            "evolve-gbt" => {
                let tf_str = args.get(2).ok_or("Uso: evolve-gbt <1D|4H|1H|15M>")?;
                GbtEvolveRunner::run(&conn, tf_str)
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            }
            "train-evolved" => {
                if args.len() > 2 {
                    return Err(format!("Argumento inesperado: {}. Uso: train-evolved", args[2]).into());
                }
                gbt::cli::evolve_live_runner::EvolveLiveRunner::train_all_evolved()
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            }
            "live-evolved" => {
                let (network_filter, server_id, _) = parse_live_flags(&args, false)?;
                gbt::cli::evolve_live_runner::EvolveLiveRunner::run_live(network_filter, server_id)
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            }
            "live" => {
                let (network_filter, server_id, tf_arg) = parse_live_flags(&args, true)?;
                let tf_str = tf_arg.ok_or(
                    "Uso: live <1D|4H|1H|15M|ALL> [--mainnet|--vst|--paper] [--server-id <u32>]",
                )?;
                let tfs = LiveRunner::parse_live_timeframes(&tf_str)
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
                LiveRunner::run_blocking_with_filter(
                    "candles.db",
                    &tfs,
                    network_filter,
                    server_id,
                )
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            }
            "vst-close-all" => {
                close_all_vst_positions("candles.db")
                    .await
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            }
            "vst-smoke" => {
                send_vst_test_trades_all_tfs("candles.db")
                    .await
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            }
            "manual" => {
                let mut selected: Option<NetworkMode> = None;
                for arg in &args[2..] {
                    match NetworkMode::parse_flag(arg) {
                        Some(mode) => {
                            if let Some(prev) = selected {
                                if prev != mode {
                                    return Err("No puedes combinar --vst y --mainnet.".into());
                                }
                            }
                            selected = Some(mode);
                        }
                        None => {
                            return Err(format!(
                                "Argumento inválido para manual: {}. Uso: manual [--vst|--mainnet]",
                                arg
                            )
                            .into());
                        }
                    }
                }
                ManualTrader::run(&conn, selected)
                    .await
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            }
            "help" => {
                println!("Uso de GBT:");
                println!("  cargo run                -> Inicia la Terminal Cuantitativa Interactiva");
                println!("  cargo run -- interactive -> Inicia la Terminal Cuantitativa Interactiva");
                println!("  cargo run -- bench-gbt <1D|4H|1H|15M> [--hedge] [--save-dashboard|--no-dashboard]");
                println!("  cargo run -- bench-complete [--models=<1D,4H,1H,15m,5m|ALL>] [--hedge] [--save-dashboard|--no-dashboard]");
                println!("  cargo run -- evolve-gbt <1D|4H|1H|15M>");
                println!("  cargo run -- train-evolved");
                println!("  cargo run -- live-evolved [--mainnet|--vst|--paper] [--server-id <u32>]");
                println!("  cargo run -- live <1D|4H|1H|15M|ALL> [--mainnet|--vst|--paper] [--server-id <u32>]");
                println!("  cargo run -- manual [--vst|--mainnet]");
                println!("  cargo run -- vst-close-all");
                println!("  cargo run -- vst-smoke");
            }
            _ => {
                println!("Comando desconocido: {}. Ejecuta 'cargo run' para la terminal interactiva.", args[1]);
            }
        }
    }

    Ok(())
}
