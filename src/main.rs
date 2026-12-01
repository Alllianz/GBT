use std::env;
use gbt::cli::{
    CompleteBacktestRunner, CompleteTimeframeSelector, GbtBenchmarkRunner, GbtEvolveRunner,
    InteractiveApp,
};
use gbt::live::{
    close_all_vst_positions, send_vst_test_trades_all_tfs, LiveRunner, ManualTrader, NetworkMode,
};
use gbt::storage::{DbConfig, DbConnection};
use gbt::threading::ThreadingConfig;
use gbt::types::Timeframe;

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
            "live" => {
                let mut force_vst = false;
                let mut force_paper = false;
                let mut tf_arg: Option<String> = None;
                for arg in &args[2..] {
                    match arg.as_str() {
                        "--vst" => force_vst = true,
                        "--paper" => force_paper = true,
                        _ if arg.starts_with('-') => {
                            return Err(format!("Flag desconocido: {}", arg).into());
                        }
                        _ => {
                            if tf_arg.is_some() {
                                return Err(format!("Argumento inesperado: {}", arg).into());
                            }
                            tf_arg = Some(arg.clone());
                        }
                    }
                }
                let tf_str = tf_arg.ok_or("Uso: live <1D|4H|1H|15M|ALL> [--vst] [--paper]")?;
                let tfs: Vec<Timeframe> = match tf_str.trim().to_uppercase().as_str() {
                    "1D" => vec![Timeframe::D1],
                    "4H" => vec![Timeframe::H4],
                    "1H" => vec![Timeframe::H1],
                    "15M" => vec![Timeframe::M15],
                    "ALL" => vec![Timeframe::D1, Timeframe::H4, Timeframe::H1],
                    _ => {
                        return Err(format!(
                            "Timeframe inválido para live: {} (usa 1D, 4H, 1H, 15M o ALL)",
                            tf_str
                        )
                        .into())
                    }
                };
                LiveRunner::run_blocking_with_mode("candles.db", &tfs, force_vst, force_paper)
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
                println!("  cargo run -- live <1D|4H|1H|15M|ALL> [--vst] [--paper]");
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
