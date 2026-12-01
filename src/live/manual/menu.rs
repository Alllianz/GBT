use rusqlite::Connection;
use crate::cli::InputReader;
use crate::live::{BingxAccountConfig, BingxClient};
use super::account_loader::{load_accounts_for_network, mask_api_key, select_account};
use super::actions::ManualActions;
use super::network::{prompt_network_selection, NetworkMode};

pub struct ManualTrader;

impl ManualTrader {
    pub async fn run(conn: &Connection, initial_mode: Option<NetworkMode>) -> Result<(), String> {
        let mut mode = match initial_mode {
            Some(m) => m,
            None => match prompt_network_selection() {
                Some(m) => m,
                None => return Ok(()),
            },
        };

        let mut account = match Self::load_and_select(conn, mode) {
            Ok(acc) => acc,
            Err(e) => {
                println!("\n{}", e);
                return Ok(());
            }
        };

        let client = BingxClient::new()?;
        mode.print_banner();

        loop {
            Self::print_menu(mode, &account);
            let choice = InputReader::read_line();

            let res = match choice.as_str() {
                "1" => ManualActions::show_balance(&client, &account, mode).await,
                "2" => ManualActions::show_open_positions(&client, &account, mode).await,
                "3" => ManualActions::show_open_orders(&client, &account, mode).await,
                "4" => ManualActions::open_market_order(&client, &account, mode).await,
                "5" => ManualActions::close_single_position(&client, &account, mode).await,
                "6" => ManualActions::close_all_positions(&client, &account, mode).await,
                "7" => ManualActions::cancel_symbol_orders(&client, &account, mode).await,
                "8" => {
                    if let Some(new_mode) = prompt_network_selection() {
                        match Self::load_and_select(conn, new_mode) {
                            Ok(new_acc) => {
                                mode = new_mode;
                                account = new_acc;
                                mode.print_banner();
                            }
                            Err(e) => println!("\n{}", e),
                        }
                    }
                    Ok(())
                }
                "0" => break,
                _ => {
                    println!("Opción no válida. Selecciona una opción entre 0 y 8.");
                    Ok(())
                }
            };

            if let Err(e) = res {
                eprintln!("\nError: {}\n", e);
            }
        }

        Ok(())
    }

    fn load_and_select(
        conn: &Connection,
        mode: NetworkMode,
    ) -> Result<BingxAccountConfig, String> {
        let accounts = load_accounts_for_network(conn, mode)?;
        select_account(&accounts, mode)
    }

    fn print_menu(mode: NetworkMode, account: &BingxAccountConfig) {
        println!();
        if mode.is_mainnet() {
            println!("\x1b[1;31m[MAINNET - DINERO REAL]\x1b[0m {} | ID {} | Key: {}",
                account.name,
                account.id,
                mask_api_key(&account.api_key)
            );
        } else {
            println!("[VST DEMO] {} | ID {} | Key: {}",
                account.name,
                account.id,
                mask_api_key(&account.api_key)
            );
        }
        println!("---------------------------------------------------------------");
        println!("  [1] Ver balance / equity / margen disponible");
        println!("  [2] Ver posiciones abiertas (todos los símbolos)");
        println!("  [3] Ver órdenes abiertas");
        println!("  [4] Abrir orden MARKET (con SL/TP opcional)");
        println!("  [5] Cerrar una posición (total o parcial)");
        println!("  [6] Cerrar TODAS las posiciones (+ cancelar órdenes)");
        println!("  [7] Cancelar todas las órdenes abiertas de un símbolo");
        println!("  [8] Cambiar de red (VST / MAINNET)");
        println!("  [0] Salir");
        println!("---------------------------------------------------------------");
        print!("Opción [0-8]: ");
    }
}
