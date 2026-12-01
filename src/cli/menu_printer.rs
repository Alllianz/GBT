pub struct MenuPrinter;

impl MenuPrinter {
    pub fn print_main_banner() {
        println!();
        println!("===============================================================");
        println!("       🚀 GBT (Gradient Boosted Trader) - TERMINAL CUANTITATIVA ");
        println!("===============================================================");
        println!("  [1] Modelo 1D (Backtest IS/OOS + Guardar Pesos)");
        println!("  [2] Modelo 4H (Backtest IS/OOS + Guardar Pesos)");
        println!("  [3] Modelo 1H (Backtest IS/OOS + Guardar Pesos)");
        println!("  [4] Backtest Completo (Elegir Modelos: 1D / 4H / 1H / 15m / 5m en Cuenta Unica)");
        println!("  [5] DB (Inventario / Sincronizar Velas)");
        println!("  [6] Trading en Vivo (BingX Perpetuals)");
        println!("  [0] Salir");
        println!("===============================================================");
        print!("Selecciona una opción [0-6]: ");
    }

    pub fn print_db_menu() {
        println!();
        println!("---------------------------------------------------------------");
        println!("                 📁 MENÚ DB: GESTIÓN DE VELAS                  ");
        println!("---------------------------------------------------------------");
        println!("  [1] Ver inventario de velas guardadas por timeframe");
        println!("  [2] Descargar/Sincronizar velas para un timeframe específico");
        println!("  [3] Sincronización masiva de todos los timeframes");
        println!("  [0] Regresar al menú principal");
        println!("---------------------------------------------------------------");
        print!("Opción [0-3]: ");
    }
}
