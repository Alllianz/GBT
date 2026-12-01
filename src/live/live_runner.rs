use std::collections::HashMap;
use std::time::Duration;
use chrono::Utc;
use rusqlite::Connection;
use crate::downloader::DownloaderService;
use crate::storage::{DbConfig, DbConnection, KlineRepository};
use crate::types::{HedgeSignal, Kline, Timeframe};
use super::bingx_types::BingxAccountConfig;
use super::live_config_db::LiveConfigDb;
use super::order_executor::OrderExecutor;
use super::signal_bridge::SignalBridge;

pub struct LiveRunner;

impl LiveRunner {
    const SYMBOL_DB: &'static str = "BTCUSDT";

    fn resolve_all_accounts(
        conn: &Connection,
        force_vst: bool,
        force_paper: bool,
    ) -> Result<Vec<BingxAccountConfig>, String> {
        if force_paper {
            return Ok(Vec::new());
        }
        let mut all_accounts = LiveConfigDb::list_accounts(conn)
            .map_err(|e| format!("Account list error: {}", e))?;
        if force_vst {
            for acct in &mut all_accounts {
                acct.is_vst = true;
            }
        }
        Ok(all_accounts)
    }

    fn resolve_accounts_for_tf(
        conn: &Connection,
        tf: Timeframe,
        force_vst: bool,
        force_paper: bool,
    ) -> Result<Vec<BingxAccountConfig>, String> {
        if force_paper {
            return Ok(Vec::new());
        }
        let mut accounts = LiveConfigDb::list_accounts_for_tf(conn, tf.as_db_str())
            .map_err(|e| format!("list_accounts_for_tf error: {}", e))?;
        if force_vst {
            for acct in &mut accounts {
                acct.is_vst = true;
            }
        }
        Ok(accounts)
    }

    fn needs_tf_evaluation(
        bridges: &HashMap<(Timeframe, i64), SignalBridge>,
        tf: Timeframe,
        accounts: &[BingxAccountConfig],
        updated_latest: i64,
    ) -> bool {
        if accounts.is_empty() {
            bridges
                .get(&(tf, 0))
                .is_none_or(|b| updated_latest > b.last_evaluated_ts())
        } else {
            accounts.iter().any(|acc| {
                bridges
                    .get(&(tf, acc.id))
                    .is_none_or(|b| updated_latest > b.last_evaluated_ts())
            })
        }
    }

    fn evaluate_account_bridge_at(
        bridges: &mut HashMap<(Timeframe, i64), SignalBridge>,
        acc_id: i64,
        tf: Timeframe,
        klines: &[Kline],
        has_long: bool,
        has_short: bool,
        now_ms: i64,
    ) -> Result<Option<(i64, HedgeSignal, f64)>, String> {
        let Some(bridge) = bridges.get_mut(&(tf, acc_id)) else {
            return Ok(None);
        };
        bridge.evaluate_closed_candle_at(klines, has_long, has_short, now_ms)
    }

    pub fn run_blocking(db_path: &str, timeframes: impl AsRef<[Timeframe]>) -> Result<(), String> {
        Self::run_blocking_with_mode(db_path, timeframes, false, false)
    }

    pub fn run_blocking_with_mode(
        db_path: &str,
        timeframes: impl AsRef<[Timeframe]>,
        force_vst: bool,
        force_paper: bool,
    ) -> Result<(), String> {
        let tfs = timeframes.as_ref().to_vec();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            tokio::task::block_in_place(|| {
                handle.block_on(Self::run_async_with_mode(db_path, tfs, force_vst, force_paper))
            })
        } else {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("Failed to build tokio runtime: {}", e))?;
            rt.block_on(Self::run_async_with_mode(db_path, tfs, force_vst, force_paper))
        }
    }

    pub async fn run_async(db_path: &str, timeframes: impl AsRef<[Timeframe]>) -> Result<(), String> {
        Self::run_async_with_mode(db_path, timeframes, false, false).await
    }

    pub async fn run_async_with_mode(
        db_path: &str,
        timeframes: impl AsRef<[Timeframe]>,
        force_vst: bool,
        force_paper: bool,
    ) -> Result<(), String> {
        let timeframes = timeframes.as_ref().to_vec();
        if timeframes.is_empty() {
            return Err("LiveRunner requires at least one timeframe".to_string());
        }

        let mut conn = DbConnection::open(&DbConfig::new(db_path))
            .map_err(|e| format!("DB open error: {}", e))?;
        LiveConfigDb::init_schema(&conn)
            .map_err(|e| format!("LiveConfigDb init error: {}", e))?;

        let mut bridges: HashMap<(Timeframe, i64), SignalBridge> = HashMap::new();
        let mut warmups: HashMap<Timeframe, usize> = HashMap::new();
        for &tf in &timeframes {
            let bridge = SignalBridge::new(tf)?;
            warmups.insert(tf, bridge.required_warmup_bars());
            bridges.insert((tf, 0), bridge);
        }

        let downloader = DownloaderService::new(Self::SYMBOL_DB)
            .map_err(|e| format!("Downloader init error: {}", e))?;
        let executor = OrderExecutor::new()?;

        let all_accounts = Self::resolve_all_accounts(&conn, force_vst, force_paper)?;
        let enabled_count = all_accounts.iter().filter(|a| a.enabled).count();
        let mode_label = if force_paper {
            "PAPER (forced)"
        } else if force_vst {
            "VST (forced)"
        } else {
            "DB-CONFIG"
        };
        println!(
            "[LIVE] Started | Mode: {} | TFs: {:?} | Enabled accounts: {} (Paper $10,000 fallback if 0 for TF)",
            mode_label,
            timeframes
                .iter()
                .map(|tf| tf.as_db_str())
                .collect::<Vec<_>>(),
            enabled_count
        );

        for &tf in &timeframes {
            match downloader.sync_timeframe(&mut conn, tf, None).await {
                Ok(n) => println!("[SYNC] [{}] Initial sync inserted {} klines", tf, n),
                Err(e) => eprintln!("[SYNC WARN] [{}] Initial sync error: {}", tf, e),
            }
        }

        loop {
            for &tf in &timeframes {
                let tf_ms = tf.duration_millis();
                let now_ms = Utc::now().timestamp_millis();

                let latest_ts = match KlineRepository::get_latest_timestamp(&conn, Self::SYMBOL_DB, tf) {
                    Ok(ts) => ts,
                    Err(e) => {
                        eprintln!("[DB WARN] [{}] latest_ts error: {}", tf, e);
                        continue;
                    }
                };

                let should_sync = match latest_ts {
                    None => true,
                    Some(ts) => now_ms >= ts.saturating_add(tf_ms.saturating_mul(2)).saturating_add(1500),
                };

                if should_sync {
                    if let Err(e) = downloader.sync_timeframe(&mut conn, tf, None).await {
                        eprintln!("[SYNC WARN] [{}] sync error: {}", tf, e);
                    }
                }

                let updated_latest = match KlineRepository::get_latest_timestamp(&conn, Self::SYMBOL_DB, tf) {
                    Ok(Some(ts)) => ts,
                    Ok(None) => continue,
                    Err(e) => {
                        eprintln!("[DB WARN] [{}] re-check latest_ts error: {}", tf, e);
                        continue;
                    }
                };

                let eval_now_ms = Utc::now().timestamp_millis();
                let close_time = updated_latest.saturating_add(tf_ms).saturating_sub(1);
                if close_time > eval_now_ms.saturating_sub(1500) {
                    continue;
                }

                let accounts = match Self::resolve_accounts_for_tf(&conn, tf, force_vst, force_paper) {
                    Ok(a) => a,
                    Err(e) => {
                        eprintln!("[DB WARN] [{}] {}", tf, e);
                        continue;
                    }
                };

                if !Self::needs_tf_evaluation(&bridges, tf, &accounts, updated_latest) {
                    continue;
                }

                let warmup = warmups.get(&tf).copied().unwrap_or(60);
                let min_bars = warmup.saturating_add(250);
                let start_ts = updated_latest
                    .saturating_sub((min_bars.saturating_add(50) as i64).saturating_mul(tf_ms));
                let mut klines = match KlineRepository::load_range(
                    &conn,
                    Self::SYMBOL_DB,
                    tf,
                    start_ts,
                    updated_latest,
                ) {
                    Ok(k) => k,
                    Err(e) => {
                        eprintln!("[DB WARN] [{}] load_range error: {}", tf, e);
                        continue;
                    }
                };
                if klines.len() < min_bars {
                    if let Ok(all) = KlineRepository::load_all(&conn, Self::SYMBOL_DB, tf) {
                        klines = all;
                    }
                }

                if accounts.is_empty() {
                    let (has_long, has_short) = executor.paper_has_legs(tf);
                    let bridge = match bridges.get_mut(&(tf, 0)) {
                        Some(b) => b,
                        None => continue,
                    };
                    match bridge.evaluate_closed_candle(&conn, &klines, has_long, has_short) {
                        Ok(Some((candle_open_ms, signal, close_price))) => {
                            println!(
                                "[SIGNAL] [{}] PAPER open_ms={} close={:.2} L={:?} S={:?}",
                                tf, candle_open_ms, close_price, signal.long, signal.short
                            );
                            match executor.execute_paper(tf, candle_open_ms, &signal, close_price) {
                                Ok(logs) => {
                                    for line in logs {
                                        println!("{}", line);
                                    }
                                }
                                Err(e) => eprintln!("[PAPER ERR] [{}] {}", tf, e),
                            }
                        }
                        Ok(None) => {}
                        Err(e) => eprintln!("[SIGNAL ERR] [{}] PAPER {}", tf, e),
                    }
                } else {
                    for acc in &accounts {
                        if !bridges.contains_key(&(tf, acc.id)) {
                            match SignalBridge::new(tf) {
                                Ok(b) => {
                                    bridges.insert((tf, acc.id), b);
                                }
                                Err(e) => {
                                    eprintln!("[SIGNAL ERR] [{}] {} init: {}", tf, acc.name, e);
                                    continue;
                                }
                            }
                        }
                        let bridge = match bridges.get_mut(&(tf, acc.id)) {
                            Some(b) => b,
                            None => continue,
                        };
                        if updated_latest <= bridge.last_evaluated_ts() {
                            continue;
                        }

                        let (has_long, has_short) = match executor.fetch_open_legs(acc).await {
                            Ok(legs) => legs,
                            Err(e) => {
                                eprintln!("[BINGX WARN] [{}] {} fetch_open_legs: {}", tf, acc.name, e);
                                continue;
                            }
                        };

                        let eval_ts = Utc::now().timestamp_millis();
                        match Self::evaluate_account_bridge_at(
                            &mut bridges,
                            acc.id,
                            tf,
                            &klines,
                            has_long,
                            has_short,
                            eval_ts,
                        ) {
                            Ok(Some((candle_open_ms, signal, close_price))) => {
                                println!(
                                    "[SIGNAL] [{}] {} open_ms={} close={:.2} L={:?} S={:?}",
                                    tf, acc.name, candle_open_ms, close_price, signal.long, signal.short
                                );
                                match executor
                                    .execute_for_account(acc, tf, candle_open_ms, &signal, close_price)
                                    .await
                                {
                                    Ok(logs) => {
                                        for line in logs {
                                            println!("{}", line);
                                        }
                                    }
                                    Err(e) => eprintln!("[BINGX ERR] {} [{}] {}", acc.name, tf, e),
                                }
                            }
                            Ok(None) => {}
                            Err(e) => eprintln!("[SIGNAL ERR] [{}] {} {}", tf, acc.name, e),
                        }
                    }
                }
            }

            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::H4FeatureMatrix;
    use crate::models::{ModelConfig, TreeBoostHedgeConfig, TreeBoostModel, TreeBoostStrategy};
    use crate::types::HedgeLegAction;

    fn make_h4_klines(count: usize, start_ts: i64) -> Vec<Kline> {
        let step = Timeframe::H4.duration_millis();
        (0..count)
            .map(|i| {
                let p = 50_000.0 + (i as f64) * 15.0;
                Kline {
                    timestamp: start_ts + (i as i64) * step,
                    open: p,
                    high: p + 30.0,
                    low: p - 30.0,
                    close: p + 10.0,
                    volume: 100.0 + (i as f64),
                }
            })
            .collect()
    }

    fn build_bullish_h4_bridge() -> SignalBridge {
        let tf = Timeframe::H4;
        let mut cfg = ModelConfig::for_timeframe(tf);
        cfg.set_thresholds(0.0001, -0.0001);
        let mut model = TreeBoostModel::new(cfg).with_timeframe(Some(tf));
        let f_dim = H4FeatureMatrix::num_features();
        let n_rows = 30;
        let x: Vec<f64> = (0..n_rows * f_dim).map(|i| (i as f64) * 0.01).collect();
        let y: Vec<f64> = vec![0.02; n_rows];
        model.train_from_matrix(&x, &y, f_dim).unwrap();

        let mut hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(tf), false);
        hedge_cfg.primary_cooldown_bars = 5;
        hedge_cfg.mr_cooldown_bars = 5;
        hedge_cfg.macro_ema_window = None;
        hedge_cfg.primary_min_ker = None;
        let strat = TreeBoostStrategy::new(model)
            .with_timeframe(Some(tf))
            .with_hedge_config(hedge_cfg);
        SignalBridge::from_parts(tf, strat, hedge_cfg)
    }

    fn seed_test_accounts(conn: &Connection) -> (i64, i64) {
        LiveConfigDb::init_schema(conn).unwrap();
        let prod = BingxAccountConfig {
            id: 0,
            name: "PROD_H4".to_string(),
            timeframe: "4H".to_string(),
            api_key: "k1".to_string(),
            api_secret: "s1".to_string(),
            is_vst: false,
            enabled: true,
            capital_pct: 50.0,
            leverage: 10,
        };
        let vst = BingxAccountConfig {
            id: 0,
            name: "VST_ALL".to_string(),
            timeframe: "ALL".to_string(),
            api_key: "k2".to_string(),
            api_secret: "s2".to_string(),
            is_vst: true,
            enabled: true,
            capital_pct: 50.0,
            leverage: 10,
        };
        let id1 = LiveConfigDb::upsert_account(conn, &prod).unwrap();
        let id2 = LiveConfigDb::upsert_account(conn, &vst).unwrap();
        (id1, id2)
    }

    #[test]
    fn test_force_vst_overrides_is_vst_false_to_true() {
        let conn = Connection::open_in_memory().unwrap();
        let (id1, id2) = seed_test_accounts(&conn);

        let raw_tf = LiveRunner::resolve_accounts_for_tf(&conn, Timeframe::H4, false, false).unwrap();
        assert_eq!(raw_tf.len(), 2);
        assert!(!raw_tf.iter().find(|a| a.id == id1).unwrap().is_vst);
        assert!(raw_tf.iter().find(|a| a.id == id2).unwrap().is_vst);

        let forced_tf = LiveRunner::resolve_accounts_for_tf(&conn, Timeframe::H4, true, false).unwrap();
        assert_eq!(forced_tf.len(), 2);
        assert!(forced_tf.iter().all(|a| a.is_vst));

        let forced_all = LiveRunner::resolve_all_accounts(&conn, true, false).unwrap();
        assert_eq!(forced_all.len(), 2);
        assert!(forced_all.iter().all(|a| a.is_vst));
    }

    #[test]
    fn test_force_paper_skips_live_accounts() {
        let conn = Connection::open_in_memory().unwrap();
        let _ = seed_test_accounts(&conn);

        let tf_accounts = LiveRunner::resolve_accounts_for_tf(&conn, Timeframe::H4, false, true).unwrap();
        assert!(tf_accounts.is_empty());

        let tf_accounts_both = LiveRunner::resolve_accounts_for_tf(&conn, Timeframe::H4, true, true).unwrap();
        assert!(tf_accounts_both.is_empty());

        let all_accounts = LiveRunner::resolve_all_accounts(&conn, false, true).unwrap();
        assert!(all_accounts.is_empty());
    }

    #[test]
    fn test_multi_account_open_leg_tracking_is_per_account() {
        let conn = Connection::open_in_memory().unwrap();
        let (id1, id2) = seed_test_accounts(&conn);
        let accounts = LiveRunner::resolve_accounts_for_tf(&conn, Timeframe::H4, true, false).unwrap();
        assert_eq!(accounts.len(), 2);

        let tf = Timeframe::H4;
        let step = tf.duration_millis();
        let klines = make_h4_klines(460, 1_700_000_000_000);
        let mut bridges: HashMap<(Timeframe, i64), SignalBridge> = HashMap::new();
        bridges.insert((tf, id1), build_bullish_h4_bridge());
        bridges.insert((tf, id2), build_bullish_h4_bridge());

        let k1 = &klines[..450];
        let ts1 = k1.last().unwrap().timestamp;
        let now1 = ts1 + step - 1 + 1500;
        assert!(LiveRunner::needs_tf_evaluation(&bridges, tf, &accounts, ts1));

        let out1_acc1 =
            LiveRunner::evaluate_account_bridge_at(&mut bridges, id1, tf, k1, false, false, now1)
                .unwrap()
                .unwrap();
        assert!(matches!(out1_acc1.1.long, HedgeLegAction::OpenOrKeep { .. }));

        assert!(LiveRunner::needs_tf_evaluation(&bridges, tf, &accounts, ts1));

        let out1_acc2 =
            LiveRunner::evaluate_account_bridge_at(&mut bridges, id2, tf, k1, false, false, now1)
                .unwrap()
                .unwrap();
        assert!(matches!(out1_acc2.1.long, HedgeLegAction::OpenOrKeep { .. }));
        assert!(!LiveRunner::needs_tf_evaluation(&bridges, tf, &accounts, ts1));

        let k2 = &klines[1..451];
        let ts2 = k2.last().unwrap().timestamp;
        let now2 = ts2 + step - 1 + 1500;
        let out2_acc1 =
            LiveRunner::evaluate_account_bridge_at(&mut bridges, id1, tf, k2, true, false, now2)
                .unwrap()
                .unwrap();
        let out2_acc2 =
            LiveRunner::evaluate_account_bridge_at(&mut bridges, id2, tf, k2, false, false, now2)
                .unwrap()
                .unwrap();
        assert!(matches!(out2_acc1.1.long, HedgeLegAction::OpenOrKeep { .. }));
        assert!(matches!(out2_acc2.1.long, HedgeLegAction::Close));

        let k3 = &klines[2..452];
        let ts3 = k3.last().unwrap().timestamp;
        let now3 = ts3 + step - 1 + 1500;
        let out3_acc1 =
            LiveRunner::evaluate_account_bridge_at(&mut bridges, id1, tf, k3, true, false, now3)
                .unwrap()
                .unwrap();
        let out3_acc2 =
            LiveRunner::evaluate_account_bridge_at(&mut bridges, id2, tf, k3, false, false, now3)
                .unwrap()
                .unwrap();
        assert!(matches!(out3_acc1.1.long, HedgeLegAction::OpenOrKeep { .. }));
        assert!(matches!(out3_acc2.1.long, HedgeLegAction::Close));
    }
}
