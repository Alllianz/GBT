use std::collections::BTreeSet;
use chrono::Utc;
use crate::storage::{DbConfig, DbConnection};
use super::bingx_client::BingxClient;
use super::bingx_types::BingxAccountConfig;
use super::client_order_id::ClientOrderIdGenerator;
use super::live_config_db::LiveConfigDb;

const VST_TEST_SYMBOL: &str = "BTC-USDT";
const VST_TEST_QTY_BTC: f64 = 0.001;

fn enforce_vst_only(accounts: &[BingxAccountConfig]) -> Result<(), String> {
    if accounts.is_empty() {
        return Err("No enabled accounts found in live_accounts".to_string());
    }
    for acct in accounts {
        if !acct.is_vst {
            return Err(format!(
                "VST-ONLY GUARD: account '{}' (id={}) has is_vst=false",
                acct.name, acct.id
            ));
        }
    }
    Ok(())
}

fn filter_enabled_vst_accounts(accounts: Vec<BingxAccountConfig>) -> Vec<BingxAccountConfig> {
    accounts
        .into_iter()
        .filter(|a| a.enabled && a.is_vst)
        .collect()
}

fn select_enabled_vst_account(accounts: Vec<BingxAccountConfig>) -> Result<BingxAccountConfig, String> {
    let mut enabled_vst = filter_enabled_vst_accounts(accounts);
    if enabled_vst.is_empty() {
        return Err("No enabled VST account (is_vst=true) found in live_accounts".to_string());
    }
    if let Some(pos) = enabled_vst
        .iter()
        .position(|a| a.timeframe.trim().eq_ignore_ascii_case("ALL"))
    {
        Ok(enabled_vst.swap_remove(pos))
    } else {
        Ok(enabled_vst.swap_remove(0))
    }
}

fn close_side_for_position(position_side: &str) -> Result<&'static str, String> {
    match position_side.trim().to_uppercase().as_str() {
        "LONG" => Ok("SELL"),
        "SHORT" => Ok("BUY"),
        other => Err(format!("Unsupported position_side '{}'", other)),
    }
}

pub async fn close_all_vst_positions(db_path: &str) -> Result<(), String> {
    let conn = DbConnection::open(&DbConfig::new(db_path))
        .map_err(|e| format!("DB open error: {}", e))?;
    LiveConfigDb::init_schema(&conn)
        .map_err(|e| format!("LiveConfigDb init error: {}", e))?;

    let enabled_accounts = filter_enabled_vst_accounts(
        LiveConfigDb::list_accounts(&conn).map_err(|e| format!("Account list error: {}", e))?,
    );

    enforce_vst_only(&enabled_accounts)?;

    let mut seen_keys = BTreeSet::new();
    let mut unique_vst_accounts = Vec::new();
    for acct in enabled_accounts {
        if !acct.is_vst {
            return Err(format!(
                "VST-ONLY GUARD: account '{}' (id={}) has is_vst=false",
                acct.name, acct.id
            ));
        }
        if seen_keys.insert(acct.api_key.clone()) {
            unique_vst_accounts.push(acct);
        }
    }

    let client = BingxClient::new()?;
    let base_ts_ms = Utc::now().timestamp_millis();

    for acct in &unique_vst_accounts {
        if !acct.is_vst {
            return Err(format!(
                "VST-ONLY GUARD: account '{}' (id={}) has is_vst=false",
                acct.name, acct.id
            ));
        }
        println!(
            "[VST-CLOSE] Scanning positions for account '{}' (id={}, is_vst={})",
            acct.name, acct.id, acct.is_vst
        );

        let positions = client.fetch_positions(acct, None).await?;
        let mut symbols_with_positions = BTreeSet::new();
        for pos in &positions {
            if pos.position_amt.abs() > 0.0 {
                symbols_with_positions.insert(pos.symbol.clone());
            }
        }

        for sym in &symbols_with_positions {
            let cancelled = client.cancel_all_open_orders(acct, sym).await?;
            println!(
                "[VST-CLOSE] Cancelled {} open order(s) on {}: {:?}",
                cancelled.len(),
                sym,
                cancelled
            );
        }

        let mut closed_count = 0usize;
        for (idx, pos) in positions.iter().enumerate() {
            let qty = pos.position_amt.abs();
            if qty <= 0.0 {
                continue;
            }
            let close_side = close_side_for_position(&pos.position_side)?;
            let action_tag = format!("CL{}", idx);
            let cid = ClientOrderIdGenerator::generate(
                "VST",
                base_ts_ms + idx as i64,
                &action_tag,
                acct.id,
            );
            let (res, raw_body) = client
                .open_market_order_with_raw(
                    acct,
                    &pos.symbol,
                    close_side,
                    &pos.position_side,
                    qty,
                    &cid,
                    None,
                    None,
                )
                .await?;
            closed_count += 1;
            println!(
                "[VST-CLOSE] Closed {} {} qty={} side={} | result={:?} | http={}",
                pos.symbol, pos.position_side, qty, close_side, res, raw_body
            );
        }

        let remaining = client.fetch_positions(acct, None).await?;
        println!(
            "[VST-CLOSE] Account '{}' summary: closed={} remaining_open={}",
            acct.name,
            closed_count,
            remaining.len()
        );
    }

    Ok(())
}

pub async fn send_vst_test_trades_all_tfs(db_path: &str) -> Result<(), String> {
    let conn = DbConnection::open(&DbConfig::new(db_path))
        .map_err(|e| format!("DB open error: {}", e))?;
    LiveConfigDb::init_schema(&conn)
        .map_err(|e| format!("LiveConfigDb init error: {}", e))?;

    let all_accounts = LiveConfigDb::list_accounts(&conn)
        .map_err(|e| format!("Account list error: {}", e))?;
    let acct = select_enabled_vst_account(all_accounts)?;
    if !acct.is_vst {
        return Err(format!(
            "VST-ONLY GUARD: account '{}' (id={}) has is_vst=false",
            acct.name, acct.id
        ));
    }

    let client = BingxClient::new()?;
    if let Err(err) = client.ensure_hedge_mode(&acct).await {
        println!(
            "[VST-SMOKE] WARN ensure_hedge_mode failed (proceeding): {}",
            err
        );
    }
    let mark_price = client.fetch_mark_price(acct.is_vst, VST_TEST_SYMBOL).await?;
    println!(
        "[VST-SMOKE] Account '{}' (id={}, is_vst={}) | {} mark/last price={:.2}",
        acct.name, acct.id, acct.is_vst, VST_TEST_SYMBOL, mark_price
    );

    let legs = [
        ("1D", "BUY", "LONG", mark_price * 0.97, mark_price * 1.06),
        ("4H", "BUY", "LONG", mark_price * 0.98, mark_price * 1.04),
        ("1H", "SELL", "SHORT", mark_price * 1.015, mark_price * 0.97),
        ("15M", "SELL", "SHORT", mark_price * 1.01, mark_price * 0.98),
    ];

    let base_ts_ms = Utc::now().timestamp_millis();
    for (idx, (tf, side, pos_side, sl, tp)) in legs.iter().enumerate() {
        let action = if *pos_side == "LONG" { "OL" } else { "OS" };
        let cid = ClientOrderIdGenerator::generate(tf, base_ts_ms + idx as i64, action, acct.id);
        let (res, raw_body) = client
            .open_market_order_with_raw(
                &acct,
                VST_TEST_SYMBOL,
                side,
                pos_side,
                VST_TEST_QTY_BTC,
                &cid,
                Some(*sl),
                Some(*tp),
            )
            .await?;
        println!(
            "[VST-SMOKE] TF={} {} {} qty={} sl={:.2} tp={:.2} | result={:?} | http={}",
            tf, side, pos_side, VST_TEST_QTY_BTC, sl, tp, res, raw_body
        );
    }

    let final_positions = client.fetch_positions(&acct, Some(VST_TEST_SYMBOL)).await?;
    println!(
        "[VST-SMOKE] Final {} positions ({}):",
        VST_TEST_SYMBOL,
        final_positions.len()
    );
    for pos in &final_positions {
        println!(
            "  POS symbol={} side={} amt={} avg_price={:.2} uPnL={:.4}",
            pos.symbol, pos.position_side, pos.position_amt, pos.avg_price, pos.unrealized_profit
        );
    }

    let final_orders = client.fetch_open_orders(&acct, Some(VST_TEST_SYMBOL)).await?;
    println!(
        "[VST-SMOKE] Final {} open orders ({}):",
        VST_TEST_SYMBOL,
        final_orders.len()
    );
    for ord in &final_orders {
        println!(
            "  ORD id={} symbol={} type={} side={} pos_side={} qty={} stop={:.2} price={:.2} status={} cid={}",
            ord.order_id,
            ord.symbol,
            ord.order_type,
            ord.side,
            ord.position_side,
            ord.orig_qty,
            ord.stop_price,
            ord.price,
            ord.status,
            ord.client_order_id
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_acct(id: i64, name: &str, tf: &str, is_vst: bool, enabled: bool) -> BingxAccountConfig {
        BingxAccountConfig {
            id,
            name: name.to_string(),
            timeframe: tf.to_string(),
            api_key: format!("k_{}", id),
            api_secret: format!("s_{}", id),
            is_vst,
            enabled,
            capital_pct: 50.0,
            leverage: 10,
        }
    }

    #[test]
    fn test_enforce_vst_only_rejects_non_vst_and_empty() {
        assert!(enforce_vst_only(&[]).is_err());
        let prod = vec![sample_acct(1, "PROD", "ALL", false, true)];
        assert!(enforce_vst_only(&prod).is_err());
        let vst = vec![sample_acct(2, "VST", "ALL", true, true)];
        assert!(enforce_vst_only(&vst).is_ok());
    }

    #[test]
    fn test_select_enabled_vst_account_guards_against_prod_only() {
        let only_prod = vec![sample_acct(1, "PROD", "ALL", false, true)];
        assert!(select_enabled_vst_account(only_prod).is_err());

        let disabled_vst = vec![sample_acct(2, "VST", "ALL", true, false)];
        assert!(select_enabled_vst_account(disabled_vst).is_err());

        let mixed = vec![
            sample_acct(1, "PROD", "ALL", false, true),
            sample_acct(2, "VST_4H", "4H", true, true),
            sample_acct(3, "VST_ALL", "ALL", true, true),
        ];
        let picked = select_enabled_vst_account(mixed).expect("vst account");
        assert!(picked.is_vst);
        assert_eq!(picked.id, 3);
    }

    #[test]
    fn test_filter_enabled_vst_accounts_ignores_enabled_mainnet() {
        let mixed = vec![
            sample_acct(1, "PROD_MAIN", "ALL", false, true),
            sample_acct(2, "VST_DISABLED", "4H", true, false),
            sample_acct(3, "VST_ACTIVE", "ALL", true, true),
        ];
        let filtered = filter_enabled_vst_accounts(mixed);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, 3);
        assert!(filtered[0].is_vst);
        assert!(enforce_vst_only(&filtered).is_ok());
    }

    #[test]
    fn test_close_side_mapping() {
        assert_eq!(close_side_for_position("LONG").unwrap(), "SELL");
        assert_eq!(close_side_for_position("SHORT").unwrap(), "BUY");
        assert!(close_side_for_position("BOTH").is_err());
    }
}
