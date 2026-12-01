use rusqlite::Connection;
use crate::cli::InputReader;
use crate::live::{BingxAccountConfig, LiveConfigDb};
use super::network::NetworkMode;

pub fn filter_accounts_for_network(
    accounts: Vec<BingxAccountConfig>,
    mode: NetworkMode,
) -> Vec<BingxAccountConfig> {
    accounts
        .into_iter()
        .filter(|acc| acc.enabled && acc.is_vst == mode.is_vst())
        .collect()
}

pub fn load_accounts_for_network(
    conn: &Connection,
    mode: NetworkMode,
) -> Result<Vec<BingxAccountConfig>, String> {
    let all = LiveConfigDb::list_accounts(conn)
        .map_err(|e| format!("Error leyendo cuentas BingX: {}", e))?;
    let filtered = filter_accounts_for_network(all, mode);
    if filtered.is_empty() {
        let is_vst_flag = if mode.is_vst() { 1 } else { 0 };
        return Err(format!(
            "No hay cuentas habilitadas para {} (is_vst={}). Configura una en 'Configurar API Keys BingX'.",
            mode.label(),
            is_vst_flag
        ));
    }
    Ok(filtered)
}

pub fn mask_api_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 8 {
        "****".to_string()
    } else {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{}...{}", head, tail)
    }
}

pub fn select_account(
    accounts: &[BingxAccountConfig],
    mode: NetworkMode,
) -> Result<BingxAccountConfig, String> {
    if accounts.is_empty() {
        return Err(format!("No hay cuentas habilitadas para {}.", mode.label()));
    }
    for acc in accounts {
        if !acc.enabled || acc.is_vst != mode.is_vst() {
            return Err(format!(
                "Aislamiento de red violado para cuenta ID {} ({})",
                acc.id, acc.name
            ));
        }
    }
    if accounts.len() == 1 {
        let acc = &accounts[0];
        println!(
            "Cuenta activa: [ID {}] {} | {} | TF: {} | Lev: {}x | Key: {}",
            acc.id,
            acc.name,
            mode.label(),
            acc.timeframe,
            acc.leverage,
            mask_api_key(&acc.api_key)
        );
        return Ok(acc.clone());
    }

    println!("\n--- CUENTAS DISPONIBLES ({}) ---", mode.label());
    for (idx, acc) in accounts.iter().enumerate() {
        println!(
            "  [{}] ID {} | {} | TF: {} | Cap: {:.1}% | Lev: {}x | Key: {}",
            idx + 1,
            acc.id,
            acc.name,
            acc.timeframe,
            acc.capital_pct,
            acc.leverage,
            mask_api_key(&acc.api_key)
        );
    }

    loop {
        let choice = InputReader::read_with_default(
            &format!("Selecciona cuenta [1-{}]", accounts.len()),
            1_usize,
        );
        if (1..=accounts.len()).contains(&choice) {
            return Ok(accounts[choice - 1].clone());
        }
        println!("Selección fuera de rango (1..={}).", accounts.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_acc(id: i64, is_vst: bool, enabled: bool) -> BingxAccountConfig {
        BingxAccountConfig {
            id,
            name: format!("ACC_{}", id),
            timeframe: "ALL".to_string(),
            api_key: "super_secret_api_key_123456".to_string(),
            api_secret: "super_secret_api_secret_987654".to_string(),
            is_vst,
            enabled,
            capital_pct: 100.0,
            leverage: 10,
        }
    }

    #[test]
    fn test_filter_accounts_strict_network_isolation() {
        let accounts = vec![
            sample_acc(1, true, true),
            sample_acc(2, false, true),
            sample_acc(3, true, false),
            sample_acc(4, false, false),
        ];

        let vst = filter_accounts_for_network(accounts.clone(), NetworkMode::Vst);
        assert_eq!(vst.len(), 1);
        assert_eq!(vst[0].id, 1);
        assert!(vst[0].is_vst);

        let mainnet = filter_accounts_for_network(accounts, NetworkMode::Mainnet);
        assert_eq!(mainnet.len(), 1);
        assert_eq!(mainnet[0].id, 2);
        assert!(!mainnet[0].is_vst);
    }

    #[test]
    fn test_load_accounts_from_db_empty_network_returns_clear_error() {
        let conn = Connection::open_in_memory().expect("sqlite");
        LiveConfigDb::init_schema(&conn).expect("schema");
        LiveConfigDb::upsert_account(&conn, &sample_acc(0, true, true)).expect("insert");

        let err = load_accounts_for_network(&conn, NetworkMode::Mainnet).unwrap_err();
        assert!(err.contains("MAINNET"));
        assert!(err.contains("is_vst=0"));

        let ok = load_accounts_for_network(&conn, NetworkMode::Vst).unwrap();
        assert_eq!(ok.len(), 1);
    }

    #[test]
    fn test_mask_api_key_never_exposes_full_key() {
        let masked = mask_api_key("1234567890abcdef");
        assert_eq!(masked, "1234...cdef");
        assert!(!masked.contains("567890ab"));
        assert_eq!(mask_api_key("short"), "****");
    }
}
