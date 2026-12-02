use rusqlite::Connection;
use crate::live::live_runner::LiveNetworkFilter;
use crate::live::{BingxAccountConfig, BingxClient, LiveConfigDb, LiveRunner, ManualTrader};
use crate::types::Timeframe;
use super::evolve_live_runner::EvolveLiveRunner;
use super::gbt_benchmark_runner::GbtBenchmarkRunner;
use super::input_reader::InputReader;

pub struct LiveHandler;

impl LiveHandler {
    pub async fn handle_menu(conn: &mut Connection) {
        loop {
            Self::print_menu();
            let choice = InputReader::read_line();

            match choice.as_str() {
                "1" => Self::run_live(&[Timeframe::D1]),
                "2" => Self::run_live(&[Timeframe::H4]),
                "3" => Self::run_live(&[Timeframe::H1]),
                "4" => Self::run_live(&[Timeframe::M15]),
                "5" => Self::run_live(&[Timeframe::D1, Timeframe::H4, Timeframe::H1, Timeframe::M15]),
                "6" => Self::train_and_save(conn),
                "7" => Self::configure_accounts(conn),
                "8" => Self::view_balances_and_positions(conn),
                "9" => {
                    if let Err(e) = ManualTrader::run(conn, None).await {
                        eprintln!("\n❌ Error en Trading Manual: {}\n", e);
                    }
                }
                "10" => Self::train_evolved_all(),
                "11" => Self::run_live_evolved(),
                "0" => break,
                _ => println!("Opción no válida. Selecciona una opción entre 0 y 11."),
            }
        }
    }

    fn print_menu() {
        println!();
        println!("---------------------------------------------------------------");
        println!("           TRADING EN VIVO (BINGX PERPETUALS USD-M)            ");
        println!("---------------------------------------------------------------");
        println!("  [1] Live 1D");
        println!("  [2] Live 4H");
        println!("  [3] Live 1H");
        println!("  [4] Live 15M");
        println!("  [5] Live Multi-TF (1D+4H+1H+15M)");
        println!("  [6] Entrenar & Guardar Pesos (.rkyv) [1D/4H/1H/15M]");
        println!("  [7] Configurar API Keys BingX (Mainnet/VST)");
        println!("  [8] Ver Balances & Posiciones BingX");
        println!("  [9] Trading Manual Interactivo (VST/Mainnet)");
        println!("  [10] Entrenar Multi-TF Evolved (1D+4H+1H+15M)");
        println!("  [11] Live Multi-TF Evolved (1D+4H+1H+15M)");
        println!("  [0] Volver");
        println!("---------------------------------------------------------------");
        print!("Opción [0-11]: ");
    }

    fn train_evolved_all() {
        if let Err(e) = EvolveLiveRunner::train_all_evolved() {
            eprintln!("\n❌ Error en train-evolved: {}\n", e);
        }
    }

    fn run_live_evolved() {
        let net_input = InputReader::read_with_default(
            "Filtro de red (ALL, VST, MAINNET, PAPER)",
            "ALL".to_string(),
        );
        let filter = match net_input.trim().to_uppercase().as_str() {
            "ALL" => LiveNetworkFilter::All,
            "VST" => LiveNetworkFilter::VstOnly,
            "MAINNET" => LiveNetworkFilter::MainnetOnly,
            "PAPER" => LiveNetworkFilter::Paper,
            other => {
                println!("Filtro de red no válido: {}. Usa ALL, VST, MAINNET o PAPER.", other);
                return;
            }
        };
        let server_id = InputReader::read_with_default("Server ID (>= 1)", 1_u32);
        if server_id == 0 {
            println!("Server ID debe ser >= 1.");
            return;
        }
        if let Err(e) = EvolveLiveRunner::run_live(filter, server_id) {
            eprintln!("\n❌ Error en live-evolved: {}\n", e);
        }
    }

    fn run_live(tfs: &[Timeframe]) {
        if let Err(e) = LiveRunner::run_blocking("candles.db", tfs) {
            eprintln!("\n❌ Error en LiveRunner: {}\n", e);
        }
    }

    fn train_and_save(conn: &Connection) {
        let tf_input = InputReader::read_with_default(
            "Timeframe a entrenar y guardar (1D, 4H, 1H, 15M)",
            "4H".to_string(),
        );
        let tf_upper = tf_input.trim().to_uppercase();
        if tf_upper != "1D" && tf_upper != "4H" && tf_upper != "1H" && tf_upper != "15M" {
            println!("Timeframe no válido: {}. Usa 1D, 4H, 1H o 15M.", tf_input);
            return;
        }

        if let Err(e) = GbtBenchmarkRunner::run(conn, &tf_upper, true, false) {
            eprintln!("\n❌ Error entrenando/guardando modelo [{}]: {}\n", tf_upper, e);
        } else {
            println!("✅ Pesos guardados en models/{}_model.rkyv y models/{}_meta.json", tf_upper, tf_upper);
        }
    }

    fn configure_accounts(conn: &mut Connection) {
        loop {
            match LiveConfigDb::list_accounts(conn) {
                Ok(accounts) => {
                    println!("\n--- CUENTAS BINGX CONFIGURADAS ---");
                    if accounts.is_empty() {
                        println!("  (Ninguna cuenta configurada)");
                    } else {
                        for acc in &accounts {
                            let env_label = if acc.is_vst { "VST" } else { "MAINNET" };
                            let state_label = if acc.enabled { "ACTIVA" } else { "INACTIVA" };
                            let masked_key = Self::mask_key(&acc.api_key);
                            println!(
                                "  [ID {}] {} | TF: {} | {} | {} | Cap: {:.1}% | Lev: {}x | Key: {}",
                                acc.id,
                                acc.name,
                                acc.timeframe,
                                env_label,
                                state_label,
                                acc.capital_pct,
                                acc.leverage,
                                masked_key
                            );
                        }
                    }
                }
                Err(e) => {
                    eprintln!("\n❌ Error leyendo cuentas BingX: {}\n", e);
                    return;
                }
            }

            println!("\n  [1] Agregar o actualizar cuenta");
            println!("  [2] Eliminar cuenta por ID");
            println!("  [0] Volver");
            print!("Opción [0-2]: ");
            let action = InputReader::read_line();

            match action.as_str() {
                "1" => {
                    let id = InputReader::read_with_default("ID de cuenta (0 para crear nueva)", 0_i64);
                    let name = InputReader::read_with_default("Nombre identificador", "BingX_Main".to_string());
                    let tf = InputReader::read_with_default(
                        "Timeframe asignado (1D, 4H, 1H, 15M, ALL)",
                        "ALL".to_string(),
                    )
                        .trim()
                        .to_uppercase();
                    let vst_str = InputReader::read_with_default("¿Usar cuenta demo VST? (s/n)", "s".to_string());
                    let is_vst = vst_str.trim().eq_ignore_ascii_case("s");

                    print!("API Key: ");
                    let api_key = InputReader::read_line();
                    print!("API Secret: ");
                    let api_secret = InputReader::read_line();

                    if api_key.is_empty() || api_secret.is_empty() {
                        println!("API Key y API Secret son obligatorios.");
                        continue;
                    }

                    let capital_pct = InputReader::read_with_default("Porcentaje de capital (%)", 100.0_f64);
                    let leverage = InputReader::read_with_default("Apalancamiento (x)", 20_u32);
                    let enabled_str = InputReader::read_with_default("¿Cuenta habilitada? (s/n)", "s".to_string());
                    let enabled = enabled_str.trim().eq_ignore_ascii_case("s");

                    let cfg = BingxAccountConfig {
                        id,
                        name,
                        timeframe: tf,
                        api_key,
                        api_secret,
                        is_vst,
                        enabled,
                        capital_pct,
                        leverage,
                    };

                    match LiveConfigDb::upsert_account(conn, &cfg) {
                        Ok(saved_id) => {
                            println!("✅ Cuenta guardada con ID {}.", saved_id);
                            let test_str = InputReader::read_with_default("¿Probar conexión ahora? (s/n)", "s".to_string());
                            if test_str.trim().eq_ignore_ascii_case("s") {
                                match Self::run_async(async move {
                                    let client = BingxClient::new()?;
                                    client.test_connection(&cfg).await
                                }) {
                                    Ok(info) => {
                                        println!(
                                            "✅ Conexión OK [{} | {}]: Balance = {:.4} USDT | Margen Libre = {:.4} USDT",
                                            info.name,
                                            if info.is_vst { "VST" } else { "MAINNET" },
                                            info.balance,
                                            info.available_margin
                                        );
                                    }
                                    Err(e) => eprintln!("❌ Falló la conexión a BingX: {}", e),
                                }
                            }
                        }
                        Err(e) => eprintln!("❌ Error guardando cuenta: {}", e),
                    }
                }
                "2" => {
                    let id = InputReader::read_with_default("ID de cuenta a eliminar", 0_i64);
                    if id <= 0 {
                        println!("ID inválido.");
                        continue;
                    }
                    match LiveConfigDb::delete_account(conn, id) {
                        Ok(rows) if rows > 0 => println!("✅ Cuenta {} eliminada.", id),
                        Ok(_) => println!("No se encontró ninguna cuenta con ID {}.", id),
                        Err(e) => eprintln!("❌ Error eliminando cuenta: {}", e),
                    }
                }
                "0" => break,
                _ => println!("Opción no válida."),
            }
        }
    }

    fn view_balances_and_positions(conn: &Connection) {
        let accounts = match LiveConfigDb::list_accounts(conn) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("\n❌ Error leyendo cuentas BingX: {}\n", e);
                return;
            }
        };

        if accounts.is_empty() {
            println!("\nNo hay cuentas BingX configuradas. Usa la opción [7] primero.");
            return;
        }

        let res = Self::run_async(async move {
            let client = BingxClient::new()?;
            let mut report = Vec::with_capacity(accounts.len());
            for acc in accounts {
                let bal = client.get_balance(&acc).await;
                let pos = client.get_open_positions(&acc, "BTCUSDT").await;
                report.push((acc, bal, pos));
            }
            Ok::<_, String>(report)
        });

        match res {
            Ok(rows) => {
                println!("\n--- BALANCES Y POSICIONES BINGX ---");
                for (acc, bal_res, pos_res) in rows {
                    let env_label = if acc.is_vst { "VST" } else { "MAINNET" };
                    println!("\n[ID {}] {} ({} | TF: {})", acc.id, acc.name, env_label, acc.timeframe);
                    match bal_res {
                        Ok(info) => println!(
                            "  Balance: {:.4} USDT | Margen Disponible: {:.4} USDT",
                            info.balance, info.available_margin
                        ),
                        Err(e) => println!("  ❌ Error consultando balance: {}", e),
                    }
                    match pos_res {
                        Ok(positions) => {
                            if positions.is_empty() {
                                println!("  Posiciones abiertas (BTC-USDT): Ninguna");
                            } else {
                                for p in positions {
                                    println!(
                                        "  Posición: {} {} | Qty: {:.4} | AvgPrice: {:.2} | uPnL: {:+.4} USDT",
                                        p.symbol,
                                        p.position_side,
                                        p.position_amt,
                                        p.avg_price,
                                        p.unrealized_profit
                                    );
                                }
                            }
                        }
                        Err(e) => println!("  ❌ Error consultando posiciones: {}", e),
                    }
                }
            }
            Err(e) => eprintln!("\n❌ Error ejecutando consulta BingX: {}\n", e),
        }
    }

    fn run_async<F, T>(fut: F) -> Result<T, String>
    where
        F: std::future::Future<Output = Result<T, String>> + Send + 'static,
        T: Send + 'static,
    {
        let handle = std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new()
                .map_err(|e| format!("Error creando runtime Tokio: {}", e))?;
            rt.block_on(fut)
        });
        handle
            .join()
            .map_err(|_| "Error inesperado en hilo Tokio".to_string())?
    }

    fn mask_key(key: &str) -> String {
        let len = key.len();
        if len <= 8 {
            "****".to_string()
        } else {
            format!("{}...{}", &key[..4], &key[len - 4..])
        }
    }
}
