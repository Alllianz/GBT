use rusqlite::Connection;
use crate::types::Timeframe;
use super::complete_backtest_runner::CompleteBacktestRunner;
use super::complete_timeframe_selector::CompleteTimeframeSelector;
use super::db_handler::DbHandler;
use super::gbt_benchmark_runner::GbtBenchmarkRunner;
use super::input_reader::InputReader;
use super::live_handler::LiveHandler;
use super::menu_printer::MenuPrinter;

pub struct InteractiveApp;

impl Default for InteractiveApp {
    fn default() -> Self {
        Self::new()
    }
}

impl InteractiveApp {
    pub fn new() -> Self {
        Self
    }

    pub async fn run(&mut self, conn: &mut Connection) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        loop {
            MenuPrinter::print_main_banner();
            let option = InputReader::read_line();

            match option.as_str() {
                "1" => {
                    if let Err(e) = GbtBenchmarkRunner::run(conn, Timeframe::D1.as_db_str(), true, true) {
                        eprintln!("\n❌ Error durante la operación: {}\n", e);
                    }
                }
                "2" => {
                    if let Err(e) = GbtBenchmarkRunner::run(conn, Timeframe::H4.as_db_str(), true, true) {
                        eprintln!("\n❌ Error durante la operación: {}\n", e);
                    }
                }
                "3" => {
                    if let Err(e) = GbtBenchmarkRunner::run(conn, Timeframe::H1.as_db_str(), true, true) {
                        eprintln!("\n❌ Error durante la operación: {}\n", e);
                    }
                }
                "4" => {
                    let tfs = CompleteTimeframeSelector::prompt();
                    if let Err(e) = CompleteBacktestRunner::run_with_timeframes(conn, &tfs, true, true) {
                        eprintln!("\n❌ Error durante la operación: {}\n", e);
                    }
                }
                "5" => {
                    if let Err(e) = DbHandler::handle(conn).await {
                        eprintln!("\n❌ Error durante la operación: {}\n", e);
                    }
                }
                "6" => {
                    LiveHandler::handle_menu(conn).await;
                }
                "0" => {
                    println!("\n👋 Finalizando sesión de GBT. ¡Hasta luego!");
                    break;
                }
                _ => {
                    println!("Opción no válida. Por favor, selecciona una opción entre 0 y 6.");
                }
            }
        }
        Ok(())
    }
}
