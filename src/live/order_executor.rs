use std::collections::HashMap;
use std::sync::Mutex;
use chrono::Utc;
use crate::types::{HedgeLegAction, HedgeSignal, Timeframe};
use super::bingx_client::BingxClient;
use super::bingx_types::{BingxAccountConfig, BingxOrderRecord, OrderPlacementResult};
use super::client_order_id::ClientOrderIdGenerator;

pub struct OrderExecutor {
    client: BingxClient,
    paper_positions: Mutex<HashMap<String, (f64, f64, Option<f64>, Option<f64>, f64)>>,
    paper_balance: Mutex<f64>,
    paper_capital_pct: f64,
    paper_leverage: u32,
    tf_long_qty: Mutex<HashMap<String, f64>>,
    tf_short_qty: Mutex<HashMap<String, f64>>,
    tf_long_sl_tp: Mutex<HashMap<String, (Option<f64>, Option<f64>)>>,
    tf_short_sl_tp: Mutex<HashMap<String, (Option<f64>, Option<f64>)>>,
    hedge_mode_ready: Mutex<HashMap<i64, bool>>,
}

impl OrderExecutor {
    pub const SYMBOL: &'static str = "BTC-USDT";
    const PAPER_TAKER_FEE: f64 = 0.0005;
    const EXEC_WINDOW_MS: i64 = 120_000;
    const SL_TP_CHANGE_TOL_PCT: f64 = 0.0005;

    pub fn new() -> Result<Self, String> {
        Ok(Self {
            client: BingxClient::new()?,
            paper_positions: Mutex::new(HashMap::new()),
            paper_balance: Mutex::new(10_000.0),
            paper_capital_pct: 100.0,
            paper_leverage: 10,
            tf_long_qty: Mutex::new(HashMap::new()),
            tf_short_qty: Mutex::new(HashMap::new()),
            tf_long_sl_tp: Mutex::new(HashMap::new()),
            tf_short_sl_tp: Mutex::new(HashMap::new()),
            hedge_mode_ready: Mutex::new(HashMap::new()),
        })
    }

    pub fn with_paper_config(mut self, capital_pct: f64, leverage: u32) -> Self {
        self.paper_capital_pct = if capital_pct.is_finite() {
            capital_pct.clamp(0.0, 100.0)
        } else {
            100.0
        };
        self.paper_leverage = leverage.max(1);
        self
    }

    pub fn round_qty(qty: f64, decimals: usize) -> f64 {
        if !qty.is_finite() || qty <= 0.0 {
            return 0.0;
        }
        let factor = 10_f64.powi(decimals.min(12) as i32);
        ((qty + 1e-12) * factor).floor() / factor
    }

    pub fn round_qty_4(qty: f64) -> f64 {
        Self::round_qty(qty, 4)
    }

    fn min_qty_step(decimals: usize) -> f64 {
        10_f64.powi(-(decimals.min(12) as i32))
    }

    pub fn within_execution_window(candle_open_ms: i64, tf: Timeframe, now_ms: i64) -> bool {
        let candle_close_ms = candle_open_ms.saturating_add(tf.duration_millis());
        let deadline = candle_close_ms.saturating_add(Self::EXEC_WINDOW_MS);
        now_ms >= candle_close_ms && now_ms <= deadline
    }

    pub fn tf_leg_key_label(account_id: i64, tf_label: &str) -> String {
        let tf_clean: String = tf_label
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        format!("{}:{}", account_id, tf_clean)
    }

    pub fn tf_leg_key(account_id: i64, tf: Timeframe) -> String {
        Self::tf_leg_key_label(account_id, tf.as_db_str())
    }

    pub fn tracked_tf_legs(&self, account_id: i64, tf: Timeframe) -> (f64, f64) {
        let key = Self::tf_leg_key(account_id, tf);
        (
            Self::get_tf_qty(&self.tf_long_qty, &key),
            Self::get_tf_qty(&self.tf_short_qty, &key),
        )
    }

    pub fn has_tf_legs_open(
        &self,
        acc_id: i64,
        tf_label: &str,
        ex_long: bool,
        ex_short: bool,
    ) -> (bool, bool) {
        let key = Self::tf_leg_key_label(acc_id, tf_label);
        let long_qty = Self::get_tf_qty(&self.tf_long_qty, &key);
        let short_qty = Self::get_tf_qty(&self.tf_short_qty, &key);
        (long_qty > 0.0 && ex_long, short_qty > 0.0 && ex_short)
    }

    pub fn reconstruct_tf_net_quantities(
        orders: &[BingxOrderRecord],
        tfs: &[Timeframe],
        long_amt: f64,
        short_amt: f64,
    ) -> HashMap<String, (f64, f64)> {
        let mut indexed: Vec<(usize, &BingxOrderRecord)> = orders.iter().enumerate().collect();
        indexed.sort_by(|(idx_a, a), (idx_b, b)| {
            a.update_time
                .cmp(&b.update_time)
                .then_with(|| idx_a.cmp(idx_b))
        });

        let mut result = HashMap::new();
        for &tf in tfs {
            let tf_lower = tf.as_db_str().to_ascii_lowercase();
            let prefix = format!("gbt-{}-", tf_lower);
            let mut net_long = 0.0_f64;
            let mut net_short = 0.0_f64;

            for &(_, ord) in &indexed {
                let is_filled = matches!(ord.status.as_str(), "FILLED" | "PARTIALLY_FILLED")
                    && ord.executed_qty.is_finite()
                    && ord.executed_qty > 0.0;
                if !is_filled {
                    continue;
                }
                if !ord.client_order_id.to_ascii_lowercase().starts_with(&prefix) {
                    continue;
                }
                match (ord.position_side.as_str(), ord.side.as_str()) {
                    ("LONG", "BUY") => net_long += ord.executed_qty,
                    ("LONG", "SELL") => net_long = (net_long - ord.executed_qty).max(0.0),
                    ("SHORT", "SELL") => net_short += ord.executed_qty,
                    ("SHORT", "BUY") => net_short = (net_short - ord.executed_qty).max(0.0),
                    _ => {}
                }
            }

            let capped_long = if long_amt.is_finite() && long_amt >= 1e-8 && net_long >= 1e-8 {
                net_long.min(long_amt)
            } else {
                0.0
            };
            let capped_short = if short_amt.is_finite() && short_amt >= 1e-8 && net_short >= 1e-8 {
                net_short.min(short_amt)
            } else {
                0.0
            };

            result.insert(tf_lower, (capped_long, capped_short));
        }
        result
    }

    pub fn reconcile_from_orders(
        &self,
        account_id: i64,
        orders: &[BingxOrderRecord],
        tfs: &[Timeframe],
        long_amt: f64,
        short_amt: f64,
    ) {
        self.apply_reconstructed_tf_quantities(account_id, orders, tfs, long_amt, short_amt);
    }

    fn is_slow_tf_label(tf_lower: &str) -> bool {
        matches!(tf_lower, "1d" | "4h")
    }

    fn tf_side_seen_in_filled_orders(orders: &[BingxOrderRecord], tf_lower: &str) -> (bool, bool) {
        let prefix = format!("gbt-{}-", tf_lower);
        let mut seen_long = false;
        let mut seen_short = false;
        for ord in orders {
            let is_filled = matches!(ord.status.as_str(), "FILLED" | "PARTIALLY_FILLED")
                && ord.executed_qty.is_finite()
                && ord.executed_qty > 0.0;
            if !is_filled
                || !ord
                    .client_order_id
                    .to_ascii_lowercase()
                    .starts_with(&prefix)
            {
                continue;
            }
            match ord.position_side.as_str() {
                "LONG" => seen_long = true,
                "SHORT" => seen_short = true,
                _ => {}
            }
        }
        (seen_long, seen_short)
    }

    pub fn apply_reconstructed_tf_quantities(
        &self,
        account_id: i64,
        orders: &[BingxOrderRecord],
        tfs: &[Timeframe],
        long_amt: f64,
        short_amt: f64,
    ) {
        let reconstructed =
            Self::reconstruct_tf_net_quantities(orders, tfs, long_amt, short_amt);
        let ex_long_open = long_amt.is_finite() && long_amt >= 1e-8;
        let ex_short_open = short_amt.is_finite() && short_amt >= 1e-8;
        let sum_rec_long: f64 = reconstructed.values().map(|(l, _)| *l).sum();
        let sum_rec_short: f64 = reconstructed.values().map(|(_, s)| *s).sum();
        let mut rem_long = if ex_long_open {
            (long_amt - sum_rec_long).max(0.0)
        } else {
            0.0
        };
        let mut rem_short = if ex_short_open {
            (short_amt - sum_rec_short).max(0.0)
        } else {
            0.0
        };

        for &tf in tfs {
            let tf_lower = tf.as_db_str().to_ascii_lowercase();
            let (rec_long, rec_short) = reconstructed.get(&tf_lower).copied().unwrap_or((0.0, 0.0));
            let key = Self::tf_leg_key_label(account_id, &tf_lower);
            let (seen_long, seen_short) = Self::tf_side_seen_in_filled_orders(orders, &tf_lower);
            let is_slow = Self::is_slow_tf_label(&tf_lower);

            let prev_long = Self::get_tf_qty(&self.tf_long_qty, &key);
            let qty_long = if is_slow && ex_long_open && !seen_long && prev_long >= 1e-8 {
                let preserved = prev_long.min(rem_long);
                rem_long = (rem_long - preserved).max(0.0);
                preserved
            } else {
                rec_long
            };

            Self::set_tf_qty(&self.tf_long_qty, &key, qty_long);
            if qty_long <= 0.0 {
                self.tf_long_sl_tp
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&key);
            }

            let prev_short = Self::get_tf_qty(&self.tf_short_qty, &key);
            let qty_short = if is_slow && ex_short_open && !seen_short && prev_short >= 1e-8 {
                let preserved = prev_short.min(rem_short);
                rem_short = (rem_short - preserved).max(0.0);
                preserved
            } else {
                rec_short
            };

            Self::set_tf_qty(&self.tf_short_qty, &key, qty_short);
            if qty_short <= 0.0 {
                self.tf_short_sl_tp
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&key);
            }
        }
    }

    pub async fn reconcile_from_exchange(
        &self,
        accounts: &[BingxAccountConfig],
        tfs: &[Timeframe],
    ) -> Result<(), String> {
        for acc in accounts {
            let positions = self.client.fetch_positions(acc, Some(Self::SYMBOL)).await?;
            let mut long_amt = 0.0;
            let mut short_amt = 0.0;
            for pos in positions {
                if pos.position_side == "LONG" {
                    long_amt += pos.position_amt;
                } else if pos.position_side == "SHORT" {
                    short_amt += pos.position_amt;
                }
            }
            let orders = match self.client.fetch_recent_orders(acc, Self::SYMBOL, 200).await {
                Ok(orders) => orders,
                Err(e) => {
                    eprintln!(
                        "[RECONCILE ERR] {} fetch_recent_orders failed, aborting reconcile: {}",
                        acc.name, e
                    );
                    return Err(e);
                }
            };
            self.reconcile_from_orders(acc.id, &orders, tfs, long_amt, short_amt);
        }
        Ok(())
    }

    fn sanitize_price(price: Option<f64>) -> Option<f64> {
        price.filter(|p| p.is_finite() && *p > 0.0)
    }

    fn price_level_changed(prev: Option<f64>, next: Option<f64>) -> bool {
        let p = Self::sanitize_price(prev);
        let n = Self::sanitize_price(next);
        match (p, n) {
            (None, None) => false,
            (Some(a), Some(b)) => (a - b).abs() / a.max(1e-9) >= Self::SL_TP_CHANGE_TOL_PCT,
            _ => true,
        }
    }

    fn get_tf_qty(map: &Mutex<HashMap<String, f64>>, key: &str) -> f64 {
        map.lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .copied()
            .unwrap_or(0.0)
    }

    fn set_tf_qty(map: &Mutex<HashMap<String, f64>>, key: &str, qty: f64) {
        let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
        if qty > 0.0 && qty.is_finite() {
            guard.insert(key.to_string(), qty);
        } else {
            guard.remove(key);
        }
    }

    fn get_tf_sl_tp(
        map: &Mutex<HashMap<String, (Option<f64>, Option<f64>)>>,
        key: &str,
    ) -> Option<(Option<f64>, Option<f64>)> {
        map.lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .copied()
    }

    fn set_tf_sl_tp(
        map: &Mutex<HashMap<String, (Option<f64>, Option<f64>)>>,
        key: &str,
        sl_tp: (Option<f64>, Option<f64>),
    ) {
        map.lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.to_string(), sl_tp);
    }

    fn remove_tf_leg(
        qty_map: &Mutex<HashMap<String, f64>>,
        sl_tp_map: &Mutex<HashMap<String, (Option<f64>, Option<f64>)>>,
        key: &str,
    ) {
        qty_map.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
        sl_tp_map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }

    fn clear_account_side(
        qty_map: &Mutex<HashMap<String, f64>>,
        sl_tp_map: &Mutex<HashMap<String, (Option<f64>, Option<f64>)>>,
        account_id: i64,
    ) {
        let prefix = format!("{}:", account_id);
        qty_map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|k, _| !k.starts_with(&prefix));
        sl_tp_map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|k, _| !k.starts_with(&prefix));
    }

    fn sum_other_tfs_for_account(
        qty_map: &Mutex<HashMap<String, f64>>,
        account_id: i64,
        current_key: &str,
    ) -> f64 {
        let prefix = format!("{}:", account_id);
        qty_map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(k, _)| k.starts_with(&prefix) && k.as_str() != current_key)
            .map(|(_, &v)| v)
            .sum()
    }

    fn is_single_tf_account(acc: &BingxAccountConfig) -> bool {
        let tf_cfg = acc.timeframe.trim();
        !tf_cfg.is_empty() && !tf_cfg.eq_ignore_ascii_case("ALL")
    }

    fn resolve_close_qty(
        acc: &BingxAccountConfig,
        exchange_amt: f64,
        tracked_qty: f64,
        other_tfs_qty: f64,
        qty_prec: usize,
    ) -> f64 {
        let min_step = Self::min_qty_step(qty_prec);
        if tracked_qty >= min_step {
            Self::round_qty(tracked_qty.min(exchange_amt), qty_prec)
        } else if Self::is_single_tf_account(acc) && other_tfs_qty < min_step {
            Self::round_qty(exchange_amt, qty_prec)
        } else {
            0.0
        }
    }

    fn has_tf_leg_open(
        acc: &BingxAccountConfig,
        exchange_amt: f64,
        tracked_qty: f64,
        other_tfs_qty: f64,
        qty_prec: usize,
    ) -> bool {
        let min_step = Self::min_qty_step(qty_prec);
        if tracked_qty >= min_step {
            exchange_amt >= min_step
        } else if Self::is_single_tf_account(acc) && other_tfs_qty < min_step {
            exchange_amt >= min_step
        } else {
            false
        }
    }

    async fn ensure_hedge_mode_cached(&self, acc: &BingxAccountConfig) -> Result<(), String> {
        let already_ready = self
            .hedge_mode_ready
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&acc.id)
            .copied()
            .unwrap_or(false);
        if already_ready {
            return Ok(());
        }
        self.client.ensure_hedge_mode(acc).await?;
        self.hedge_mode_ready
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(acc.id, true);
        Ok(())
    }

    fn paper_key(tf: Timeframe, side: &str) -> String {
        format!("{}:{}", tf.as_db_str(), side)
    }

    pub fn paper_has_legs(&self, tf: Timeframe) -> (bool, bool) {
        let guard = self.paper_positions.lock().unwrap_or_else(|e| e.into_inner());
        let has_long = guard
            .get(&Self::paper_key(tf, "LONG"))
            .is_some_and(|&(q, _, _, _, _)| q >= 0.0001);
        let has_short = guard
            .get(&Self::paper_key(tf, "SHORT"))
            .is_some_and(|&(q, _, _, _, _)| q >= 0.0001);
        (has_long, has_short)
    }

    pub fn paper_balance(&self) -> f64 {
        *self.paper_balance.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn paper_available_margin(&self) -> f64 {
        let balance = *self.paper_balance.lock().unwrap_or_else(|e| e.into_inner());
        let reserved: f64 = self
            .paper_positions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|p| p.4)
            .sum();
        (balance - reserved).max(0.0)
    }

    pub async fn fetch_open_legs(&self, acc: &BingxAccountConfig) -> Result<(bool, bool), String> {
        let positions = self.client.get_open_positions(acc, Self::SYMBOL).await?;
        let mut long_amt = 0.0;
        let mut short_amt = 0.0;
        for pos in positions {
            if pos.position_side == "LONG" {
                long_amt += pos.position_amt;
            } else if pos.position_side == "SHORT" {
                short_amt += pos.position_amt;
            }
        }
        Ok((long_amt >= 0.0001, short_amt >= 0.0001))
    }

    pub async fn execute_for_account(
        &self,
        acc: &BingxAccountConfig,
        tf: Timeframe,
        candle_open_ms: i64,
        signal: &HedgeSignal,
        close_price: f64,
    ) -> Result<Vec<String>, String> {
        let now_ms = Utc::now().timestamp_millis();
        if !Self::within_execution_window(candle_open_ms, tf, now_ms) {
            return Ok(vec![format!(
                "[SKIP] {} [{}] outside 2m execution window (open_ms={})",
                acc.name, tf, candle_open_ms
            )]);
        }
        if !close_price.is_finite() || close_price <= 0.0 {
            return Err(format!("Invalid close_price: {}", close_price));
        }

        let positions = self.client.get_open_positions(acc, Self::SYMBOL).await?;
        let mut long_amt = 0.0;
        let mut short_amt = 0.0;
        for pos in positions {
            if pos.position_side == "LONG" {
                long_amt += pos.position_amt;
            } else if pos.position_side == "SHORT" {
                short_amt += pos.position_amt;
            }
        }

        let (qty_prec, _) = self
            .client
            .fetch_symbol_precision_env(acc.is_vst, Self::SYMBOL)
            .await;
        let min_qty = Self::min_qty_step(qty_prec);

        if long_amt < min_qty {
            Self::clear_account_side(&self.tf_long_qty, &self.tf_long_sl_tp, acc.id);
        }
        if short_amt < min_qty {
            Self::clear_account_side(&self.tf_short_qty, &self.tf_short_sl_tp, acc.id);
        }

        if !Self::is_single_tf_account(acc) && (long_amt > 0.0 || short_amt > 0.0) {
            let orders = match self.client.fetch_recent_orders(acc, Self::SYMBOL, 200).await {
                Ok(orders) => orders,
                Err(e) => {
                    eprintln!(
                        "[EXEC ERR] {} [{}] fetch_recent_orders failed, aborting execution/reconcile: {}",
                        acc.name, tf, e
                    );
                    return Err(e);
                }
            };
            let mut tfs = vec![Timeframe::D1, Timeframe::H4, Timeframe::H1, Timeframe::M15];
            if !tfs.contains(&tf) {
                tfs.push(tf);
            }
            self.reconcile_from_orders(acc.id, &orders, &tfs, long_amt, short_amt);
        }

        let info = self.client.get_balance(acc).await?;
        let cap_frac = acc.capital_pct.clamp(0.0, 100.0) / 100.0;
        let lev = acc.leverage.max(1) as f64;
        let base_notional = info.balance.max(0.0) * cap_frac * lev;
        let mut avail_margin = info.available_margin.max(0.0);
        let ts_secs = candle_open_ms / 1000;
        let key = Self::tf_leg_key(acc.id, tf);
        let mut logs = Vec::new();

        let tracked_long = Self::get_tf_qty(&self.tf_long_qty, &key);
        let other_long = Self::sum_other_tfs_for_account(&self.tf_long_qty, acc.id, &key);

        match signal.long {
            HedgeLegAction::Hold => {}
            HedgeLegAction::Close => {
                let qty =
                    Self::resolve_close_qty(acc, long_amt, tracked_long, other_long, qty_prec);
                if qty >= min_qty {
                    let cid = ClientOrderIdGenerator::generate(tf.as_db_str(), ts_secs, "CL", acc.id);
                    let res = self
                        .client
                        .open_market_order(acc, Self::SYMBOL, "SELL", "LONG", qty, &cid, None, None)
                        .await?;
                    match &res {
                        OrderPlacementResult::Placed { .. } => {
                            Self::remove_tf_leg(&self.tf_long_qty, &self.tf_long_sl_tp, &key);
                        }
                        OrderPlacementResult::DuplicateIgnored { .. } => {
                            if self
                                .reconcile_from_exchange(std::slice::from_ref(acc), &[tf])
                                .await
                                .is_err()
                            {
                                Self::remove_tf_leg(&self.tf_long_qty, &self.tf_long_sl_tp, &key);
                            }
                        }
                    }
                    let _ = self
                        .client
                        .replace_sl_tp_orders(
                            acc,
                            Self::SYMBOL,
                            "LONG",
                            0.0,
                            None,
                            None,
                            tf.as_db_str(),
                            candle_open_ms,
                        )
                        .await;
                    logs.push(Self::format_order_log(&acc.name, tf, "CLOSE LONG", qty, &res));
                }
            }
            HedgeLegAction::OpenOrKeep {
                stop_loss_price,
                take_profit_price,
                size_multiplier,
                ..
            } => {
                let new_sl = Self::sanitize_price(stop_loss_price);
                let new_tp = Self::sanitize_price(take_profit_price);
                if !Self::has_tf_leg_open(acc, long_amt, tracked_long, other_long, qty_prec) {
                    if size_multiplier.is_finite() && size_multiplier > 0.0 {
                        let max_notional = avail_margin * 0.98 * lev;
                        let notional = (base_notional * size_multiplier).min(max_notional);
                        let qty = Self::round_qty(notional / close_price, qty_prec);
                        if qty >= min_qty {
                            self.ensure_hedge_mode_cached(acc).await?;
                            self.client
                                .set_leverage(acc, Self::SYMBOL, "LONG", acc.leverage.max(1))
                                .await?;
                            let cid = ClientOrderIdGenerator::generate(
                                tf.as_db_str(),
                                ts_secs,
                                "OL",
                                acc.id,
                            );
                            let res = self
                                .client
                                .open_market_order(
                                    acc,
                                    Self::SYMBOL,
                                    "BUY",
                                    "LONG",
                                    qty,
                                    &cid,
                                    None,
                                    None,
                                )
                                .await?;
                            match &res {
                                OrderPlacementResult::Placed { .. } => {
                                    Self::set_tf_qty(&self.tf_long_qty, &key, qty);
                                    if new_sl.is_some() || new_tp.is_some() {
                                        self.client
                                            .replace_sl_tp_orders(
                                                acc,
                                                Self::SYMBOL,
                                                "LONG",
                                                qty,
                                                new_sl,
                                                new_tp,
                                                tf.as_db_str(),
                                                candle_open_ms,
                                            )
                                            .await?;
                                    }
                                    Self::set_tf_sl_tp(&self.tf_long_sl_tp, &key, (new_sl, new_tp));
                                }
                                OrderPlacementResult::DuplicateIgnored { .. } => {
                                    if self
                                        .reconcile_from_exchange(std::slice::from_ref(acc), &[tf])
                                        .await
                                        .is_err()
                                        && tracked_long < min_qty
                                    {
                                        Self::set_tf_qty(&self.tf_long_qty, &key, qty);
                                        Self::set_tf_sl_tp(
                                            &self.tf_long_sl_tp,
                                            &key,
                                            (new_sl, new_tp),
                                        );
                                    }
                                }
                            }
                            let used_margin = (qty * close_price) / lev;
                            avail_margin = (avail_margin - used_margin).max(0.0);
                            logs.push(Self::format_order_log(
                                &acc.name,
                                tf,
                                "OPEN LONG",
                                qty,
                                &res,
                            ));
                        }
                    }
                } else {
                    let prev_sl_tp =
                        Self::get_tf_sl_tp(&self.tf_long_sl_tp, &key).unwrap_or((None, None));
                    if Self::price_level_changed(prev_sl_tp.0, new_sl)
                        || Self::price_level_changed(prev_sl_tp.1, new_tp)
                    {
                        let active_qty = if tracked_long >= min_qty {
                            Self::round_qty(tracked_long.min(long_amt), qty_prec)
                        } else {
                            Self::round_qty(long_amt, qty_prec)
                        };
                        if active_qty >= min_qty {
                            self.client
                                .replace_sl_tp_orders(
                                    acc,
                                    Self::SYMBOL,
                                    "LONG",
                                    active_qty,
                                    new_sl,
                                    new_tp,
                                    tf.as_db_str(),
                                    candle_open_ms,
                                )
                                .await?;
                            Self::set_tf_sl_tp(&self.tf_long_sl_tp, &key, (new_sl, new_tp));
                            logs.push(format!(
                                "[BINGX] {} [{}] UPDATE SL/TP LONG qty={:.4} sl={:?} tp={:?}",
                                acc.name, tf, active_qty, new_sl, new_tp
                            ));
                        }
                    }
                }
            }
        }

        let tracked_short = Self::get_tf_qty(&self.tf_short_qty, &key);
        let other_short = Self::sum_other_tfs_for_account(&self.tf_short_qty, acc.id, &key);

        match signal.short {
            HedgeLegAction::Hold => {}
            HedgeLegAction::Close => {
                let qty =
                    Self::resolve_close_qty(acc, short_amt, tracked_short, other_short, qty_prec);
                if qty >= min_qty {
                    let cid = ClientOrderIdGenerator::generate(tf.as_db_str(), ts_secs, "CS", acc.id);
                    let res = self
                        .client
                        .open_market_order(acc, Self::SYMBOL, "BUY", "SHORT", qty, &cid, None, None)
                        .await?;
                    match &res {
                        OrderPlacementResult::Placed { .. } => {
                            Self::remove_tf_leg(&self.tf_short_qty, &self.tf_short_sl_tp, &key);
                        }
                        OrderPlacementResult::DuplicateIgnored { .. } => {
                            if self
                                .reconcile_from_exchange(std::slice::from_ref(acc), &[tf])
                                .await
                                .is_err()
                            {
                                Self::remove_tf_leg(&self.tf_short_qty, &self.tf_short_sl_tp, &key);
                            }
                        }
                    }
                    let _ = self
                        .client
                        .replace_sl_tp_orders(
                            acc,
                            Self::SYMBOL,
                            "SHORT",
                            0.0,
                            None,
                            None,
                            tf.as_db_str(),
                            candle_open_ms,
                        )
                        .await;
                    logs.push(Self::format_order_log(&acc.name, tf, "CLOSE SHORT", qty, &res));
                }
            }
            HedgeLegAction::OpenOrKeep {
                stop_loss_price,
                take_profit_price,
                size_multiplier,
                ..
            } => {
                let new_sl = Self::sanitize_price(stop_loss_price);
                let new_tp = Self::sanitize_price(take_profit_price);
                if !Self::has_tf_leg_open(acc, short_amt, tracked_short, other_short, qty_prec) {
                    if size_multiplier.is_finite() && size_multiplier > 0.0 {
                        let max_notional = avail_margin * 0.98 * lev;
                        let notional = (base_notional * size_multiplier).min(max_notional);
                        let qty = Self::round_qty(notional / close_price, qty_prec);
                        if qty >= min_qty {
                            self.ensure_hedge_mode_cached(acc).await?;
                            self.client
                                .set_leverage(acc, Self::SYMBOL, "SHORT", acc.leverage.max(1))
                                .await?;
                            let cid = ClientOrderIdGenerator::generate(
                                tf.as_db_str(),
                                ts_secs,
                                "OS",
                                acc.id,
                            );
                            let res = self
                                .client
                                .open_market_order(
                                    acc,
                                    Self::SYMBOL,
                                    "SELL",
                                    "SHORT",
                                    qty,
                                    &cid,
                                    None,
                                    None,
                                )
                                .await?;
                            match &res {
                                OrderPlacementResult::Placed { .. } => {
                                    Self::set_tf_qty(&self.tf_short_qty, &key, qty);
                                    if new_sl.is_some() || new_tp.is_some() {
                                        self.client
                                            .replace_sl_tp_orders(
                                                acc,
                                                Self::SYMBOL,
                                                "SHORT",
                                                qty,
                                                new_sl,
                                                new_tp,
                                                tf.as_db_str(),
                                                candle_open_ms,
                                            )
                                            .await?;
                                    }
                                    Self::set_tf_sl_tp(&self.tf_short_sl_tp, &key, (new_sl, new_tp));
                                }
                                OrderPlacementResult::DuplicateIgnored { .. } => {
                                    if self
                                        .reconcile_from_exchange(std::slice::from_ref(acc), &[tf])
                                        .await
                                        .is_err()
                                        && tracked_short < min_qty
                                    {
                                        Self::set_tf_qty(&self.tf_short_qty, &key, qty);
                                        Self::set_tf_sl_tp(
                                            &self.tf_short_sl_tp,
                                            &key,
                                            (new_sl, new_tp),
                                        );
                                    }
                                }
                            }
                            logs.push(Self::format_order_log(
                                &acc.name,
                                tf,
                                "OPEN SHORT",
                                qty,
                                &res,
                            ));
                        }
                    }
                } else {
                    let prev_sl_tp =
                        Self::get_tf_sl_tp(&self.tf_short_sl_tp, &key).unwrap_or((None, None));
                    if Self::price_level_changed(prev_sl_tp.0, new_sl)
                        || Self::price_level_changed(prev_sl_tp.1, new_tp)
                    {
                        let active_qty = if tracked_short >= min_qty {
                            Self::round_qty(tracked_short.min(short_amt), qty_prec)
                        } else {
                            Self::round_qty(short_amt, qty_prec)
                        };
                        if active_qty >= min_qty {
                            self.client
                                .replace_sl_tp_orders(
                                    acc,
                                    Self::SYMBOL,
                                    "SHORT",
                                    active_qty,
                                    new_sl,
                                    new_tp,
                                    tf.as_db_str(),
                                    candle_open_ms,
                                )
                                .await?;
                            Self::set_tf_sl_tp(&self.tf_short_sl_tp, &key, (new_sl, new_tp));
                            logs.push(format!(
                                "[BINGX] {} [{}] UPDATE SL/TP SHORT qty={:.4} sl={:?} tp={:?}",
                                acc.name, tf, active_qty, new_sl, new_tp
                            ));
                        }
                    }
                }
            }
        }

        Ok(logs)
    }

    pub fn execute_paper(
        &self,
        tf: Timeframe,
        candle_open_ms: i64,
        signal: &HedgeSignal,
        close_price: f64,
    ) -> Result<Vec<String>, String> {
        self.execute_paper_at(
            tf,
            candle_open_ms,
            signal,
            close_price,
            Utc::now().timestamp_millis(),
        )
    }

    pub fn execute_paper_at(
        &self,
        tf: Timeframe,
        candle_open_ms: i64,
        signal: &HedgeSignal,
        close_price: f64,
        now_ms: i64,
    ) -> Result<Vec<String>, String> {
        self.execute_paper_candle_at(
            tf,
            candle_open_ms,
            signal,
            close_price,
            close_price,
            close_price,
            self.paper_capital_pct,
            self.paper_leverage,
            now_ms,
        )
    }

    pub fn execute_paper_candle_at(
        &self,
        tf: Timeframe,
        candle_open_ms: i64,
        signal: &HedgeSignal,
        candle_high: f64,
        candle_low: f64,
        close_price: f64,
        capital_pct: f64,
        leverage: u32,
        now_ms: i64,
    ) -> Result<Vec<String>, String> {
        if !Self::within_execution_window(candle_open_ms, tf, now_ms) {
            return Ok(vec![format!(
                "[SKIP] PAPER [{}] outside 2m execution window (open_ms={})",
                tf, candle_open_ms
            )]);
        }
        if !close_price.is_finite() || close_price <= 0.0 {
            return Err(format!("Invalid close_price: {}", close_price));
        }

        let high = if candle_high.is_finite() && candle_high > 0.0 {
            candle_high.max(close_price)
        } else {
            close_price
        };
        let low = if candle_low.is_finite() && candle_low > 0.0 {
            candle_low.min(close_price)
        } else {
            close_price
        };

        let cap_frac = if capital_pct.is_finite() {
            capital_pct.clamp(0.0, 100.0) / 100.0
        } else {
            1.0
        };
        let lev = leverage.max(1) as f64;

        let mut positions = self.paper_positions.lock().unwrap_or_else(|e| e.into_inner());
        let mut balance = self.paper_balance.lock().unwrap_or_else(|e| e.into_inner());
        let mut logs = Vec::new();

        let long_key = Self::paper_key(tf, "LONG");
        let short_key = Self::paper_key(tf, "SHORT");

        if let Some(&(qty, entry, sl_opt, tp_opt, _)) = positions.get(&long_key) {
            if qty >= 0.0001 {
                let hit_sl = sl_opt.is_some_and(|sl| sl.is_finite() && sl > 0.0 && low <= sl);
                let hit_tp = tp_opt.is_some_and(|tp| tp.is_finite() && tp > 0.0 && high >= tp);
                if hit_sl || hit_tp {
                    positions.remove(&long_key);
                    let exit_price = if hit_sl {
                        sl_opt.unwrap_or(close_price)
                    } else {
                        tp_opt.unwrap_or(close_price)
                    };
                    let gross = (exit_price - entry) * qty;
                    let fees = (entry + exit_price) * qty * Self::PAPER_TAKER_FEE;
                    let net = gross - fees;
                    *balance = (*balance + net).max(0.0);
                    let reason = if hit_sl { "SL LONG" } else { "TP LONG" };
                    logs.push(format!(
                        "[PAPER] [{}] {} qty={:.4} @ {:.2} net={:+.2} bal={:.2}",
                        tf, reason, qty, exit_price, net, *balance
                    ));
                }
            }
        }

        if let Some(&(qty, entry, sl_opt, tp_opt, _)) = positions.get(&short_key) {
            if qty >= 0.0001 {
                let hit_sl = sl_opt.is_some_and(|sl| sl.is_finite() && sl > 0.0 && high >= sl);
                let hit_tp = tp_opt.is_some_and(|tp| tp.is_finite() && tp > 0.0 && low <= tp);
                if hit_sl || hit_tp {
                    positions.remove(&short_key);
                    let exit_price = if hit_sl {
                        sl_opt.unwrap_or(close_price)
                    } else {
                        tp_opt.unwrap_or(close_price)
                    };
                    let gross = (entry - exit_price) * qty;
                    let fees = (entry + exit_price) * qty * Self::PAPER_TAKER_FEE;
                    let net = gross - fees;
                    *balance = (*balance + net).max(0.0);
                    let reason = if hit_sl { "SL SHORT" } else { "TP SHORT" };
                    logs.push(format!(
                        "[PAPER] [{}] {} qty={:.4} @ {:.2} net={:+.2} bal={:.2}",
                        tf, reason, qty, exit_price, net, *balance
                    ));
                }
            }
        }

        if matches!(signal.long, HedgeLegAction::Close) {
            if let Some((qty, entry, _, _, _)) = positions.remove(&long_key) {
                if qty >= 0.0001 {
                    let gross = (close_price - entry) * qty;
                    let fees = (entry + close_price) * qty * Self::PAPER_TAKER_FEE;
                    let net = gross - fees;
                    *balance = (*balance + net).max(0.0);
                    logs.push(format!(
                        "[PAPER] [{}] CLOSE LONG qty={:.4} @ {:.2} net={:+.2} bal={:.2}",
                        tf, qty, close_price, net, *balance
                    ));
                }
            }
        }

        if matches!(signal.short, HedgeLegAction::Close) {
            if let Some((qty, entry, _, _, _)) = positions.remove(&short_key) {
                if qty >= 0.0001 {
                    let gross = (entry - close_price) * qty;
                    let fees = (entry + close_price) * qty * Self::PAPER_TAKER_FEE;
                    let net = gross - fees;
                    *balance = (*balance + net).max(0.0);
                    logs.push(format!(
                        "[PAPER] [{}] CLOSE SHORT qty={:.4} @ {:.2} net={:+.2} bal={:.2}",
                        tf, qty, close_price, net, *balance
                    ));
                }
            }
        }

        let base_notional = balance.max(0.0) * cap_frac * lev;
        let reserved_sum: f64 = positions.values().map(|p| p.4).sum();
        let mut avail_margin = (*balance - reserved_sum).max(0.0);

        if let HedgeLegAction::OpenOrKeep {
            stop_loss_price,
            take_profit_price,
            size_multiplier,
            ..
        } = signal.long
        {
            let new_sl = Self::sanitize_price(stop_loss_price);
            let new_tp = Self::sanitize_price(take_profit_price);
            if let Some(pos) = positions.get_mut(&long_key).filter(|p| p.0 >= 0.0001) {
                if Self::price_level_changed(pos.2, new_sl)
                    || Self::price_level_changed(pos.3, new_tp)
                {
                    pos.2 = new_sl;
                    pos.3 = new_tp;
                }
            } else if size_multiplier.is_finite() && size_multiplier > 0.0 {
                let max_notional = avail_margin * 0.98 * lev;
                let notional = (base_notional * size_multiplier).min(max_notional);
                let qty = Self::round_qty_4(notional / close_price);
                if qty >= 0.0001 {
                    let reserved_margin = (qty * close_price) / lev;
                    avail_margin = (avail_margin - reserved_margin).max(0.0);
                    positions.insert(
                        long_key,
                        (qty, close_price, new_sl, new_tp, reserved_margin),
                    );
                    logs.push(format!(
                        "[PAPER] [{}] OPEN LONG qty={:.4} @ {:.2} mult={:.2} lev={:.0}x",
                        tf, qty, close_price, size_multiplier, lev
                    ));
                }
            }
        }

        if let HedgeLegAction::OpenOrKeep {
            stop_loss_price,
            take_profit_price,
            size_multiplier,
            ..
        } = signal.short
        {
            let new_sl = Self::sanitize_price(stop_loss_price);
            let new_tp = Self::sanitize_price(take_profit_price);
            if let Some(pos) = positions.get_mut(&short_key).filter(|p| p.0 >= 0.0001) {
                if Self::price_level_changed(pos.2, new_sl)
                    || Self::price_level_changed(pos.3, new_tp)
                {
                    pos.2 = new_sl;
                    pos.3 = new_tp;
                }
            } else if size_multiplier.is_finite() && size_multiplier > 0.0 {
                let max_notional = avail_margin * 0.98 * lev;
                let notional = (base_notional * size_multiplier).min(max_notional);
                let qty = Self::round_qty_4(notional / close_price);
                if qty >= 0.0001 {
                    let reserved_margin = (qty * close_price) / lev;
                    positions.insert(
                        short_key,
                        (qty, close_price, new_sl, new_tp, reserved_margin),
                    );
                    logs.push(format!(
                        "[PAPER] [{}] OPEN SHORT qty={:.4} @ {:.2} mult={:.2} lev={:.0}x",
                        tf, qty, close_price, size_multiplier, lev
                    ));
                }
            }
        }

        Ok(logs)
    }

    fn format_order_log(
        acc_name: &str,
        tf: Timeframe,
        action: &str,
        qty: f64,
        res: &OrderPlacementResult,
    ) -> String {
        match res {
            OrderPlacementResult::Placed {
                order_id,
                client_order_id,
            } => format!(
                "[BINGX] {} [{}] {} qty={:.4} oid={} cid={}",
                acc_name, tf, action, qty, order_id, client_order_id
            ),
            OrderPlacementResult::DuplicateIgnored { client_order_id } => format!(
                "[BINGX] {} [{}] {} qty={:.4} DUPLICATE cid={}",
                acc_name, tf, action, qty, client_order_id
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_round_qty_4_and_window_guard() {
        assert_eq!(OrderExecutor::round_qty_4(0.00009), 0.0);
        assert_eq!(OrderExecutor::round_qty_4(0.0001), 0.0001);
        assert_eq!(OrderExecutor::round_qty_4(0.12349), 0.1234);
        assert_eq!(OrderExecutor::round_qty_4(f64::NAN), 0.0);

        let open_ms = 1_700_000_000_000;
        let tf = Timeframe::H4;
        let close_edge = open_ms + tf.duration_millis();
        assert!(!OrderExecutor::within_execution_window(
            open_ms,
            tf,
            open_ms
        ));
        assert!(!OrderExecutor::within_execution_window(
            open_ms,
            tf,
            close_edge - 1
        ));
        assert!(OrderExecutor::within_execution_window(open_ms, tf, close_edge));
        assert!(OrderExecutor::within_execution_window(
            open_ms,
            tf,
            close_edge + 120_000
        ));
        assert!(!OrderExecutor::within_execution_window(
            open_ms,
            tf,
            close_edge + 120_001
        ));
    }

    #[test]
    fn test_paper_execution_lifecycle() {
        let exec = OrderExecutor::new().unwrap();
        let tf = Timeframe::H4;
        let open_ms = 1_700_000_000_000;
        let now_ms = open_ms + tf.duration_millis() + 5_000;

        let open_sig = HedgeSignal {
            timestamp: open_ms,
            long: HedgeLegAction::open_or_keep(1.0, None, None, 1.0),
            short: HedgeLegAction::Close,
        };
        let logs = exec
            .execute_paper_at(tf, open_ms, &open_sig, 50_000.0, now_ms)
            .unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(exec.paper_has_legs(tf), (true, false));

        let next_open_ms = open_ms + tf.duration_millis();
        let next_now_ms = next_open_ms + tf.duration_millis() + 5_000;
        let close_sig = HedgeSignal::flat(next_open_ms);
        let logs_close = exec
            .execute_paper_at(tf, next_open_ms, &close_sig, 55_000.0, next_now_ms)
            .unwrap();
        assert_eq!(logs_close.len(), 1);
        assert_eq!(exec.paper_has_legs(tf), (false, false));
        assert!(exec.paper_balance() > 10_900.0);
    }

    #[test]
    fn test_paper_sl_tp_triggers() {
        let exec = OrderExecutor::new().unwrap();
        let tf = Timeframe::H4;
        let open_ms = 1_700_000_000_000;
        let now_ms = open_ms + tf.duration_millis() + 5_000;

        let open_sig = HedgeSignal {
            timestamp: open_ms,
            long: HedgeLegAction::open_or_keep(1.0, Some(48_000.0), Some(55_000.0), 1.0),
            short: HedgeLegAction::open_or_keep(1.0, Some(52_000.0), Some(45_000.0), 1.0),
        };
        let logs_open = exec
            .execute_paper_at(tf, open_ms, &open_sig, 50_000.0, now_ms)
            .unwrap();
        assert_eq!(logs_open.len(), 2);
        assert_eq!(exec.paper_has_legs(tf), (true, true));

        let next_open_ms = open_ms + tf.duration_millis();
        let next_now_ms = next_open_ms + tf.duration_millis() + 5_000;
        let hold_sig = HedgeSignal {
            timestamp: next_open_ms,
            long: HedgeLegAction::Hold,
            short: HedgeLegAction::Hold,
        };
        let logs_trig = exec
            .execute_paper_at(tf, next_open_ms, &hold_sig, 55_000.0, next_now_ms)
            .unwrap();
        assert_eq!(logs_trig.len(), 2);
        assert!(logs_trig[0].contains("TP LONG"));
        assert!(logs_trig[1].contains("SL SHORT"));
        assert_eq!(exec.paper_has_legs(tf), (false, false));
    }

    #[test]
    fn test_paper_leverage_margin_reservation_and_intracandle_hl() {
        let exec = OrderExecutor::new().unwrap();
        let tf = Timeframe::H4;
        let open_ms = 1_700_000_000_000;
        let now_ms = open_ms + tf.duration_millis() + 5_000;

        let open_sig = HedgeSignal {
            timestamp: open_ms,
            long: HedgeLegAction::open_or_keep(1.0, Some(48_000.0), Some(55_000.0), 1.0),
            short: HedgeLegAction::Hold,
        };
        let logs = exec
            .execute_paper_candle_at(
                tf,
                open_ms,
                &open_sig,
                50_500.0,
                49_500.0,
                50_000.0,
                50.0,
                10,
                now_ms,
            )
            .unwrap();
        assert_eq!(logs.len(), 1);
        assert!((exec.paper_available_margin() - 5_000.0).abs() < 1e-6);

        let next_open_ms = open_ms + tf.duration_millis();
        let next_now_ms = next_open_ms + tf.duration_millis() + 5_000;
        let hold_sig = HedgeSignal {
            timestamp: next_open_ms,
            long: HedgeLegAction::Hold,
            short: HedgeLegAction::Hold,
        };
        let logs_hl = exec
            .execute_paper_candle_at(
                tf,
                next_open_ms,
                &hold_sig,
                55_200.0,
                49_800.0,
                51_000.0,
                50.0,
                10,
                next_now_ms,
            )
            .unwrap();
        assert_eq!(logs_hl.len(), 1);
        assert!(logs_hl[0].contains("TP LONG"));
        assert!(logs_hl[0].contains("55000.00"));
        assert_eq!(exec.paper_has_legs(tf), (false, false));
        assert!((exec.paper_available_margin() - exec.paper_balance()).abs() < 1e-6);
    }

    #[test]
    fn test_multi_tf_collision_and_sl_tp_change_threshold() {
        let exec = OrderExecutor::new().unwrap();
        let acc_all = BingxAccountConfig {
            id: 7,
            name: "ALL_ACC".to_string(),
            timeframe: "ALL".to_string(),
            api_key: "k".to_string(),
            api_secret: "s".to_string(),
            is_vst: true,
            enabled: true,
            capital_pct: 50.0,
            leverage: 10,
        };

        let key_1d = OrderExecutor::tf_leg_key(acc_all.id, Timeframe::D1);
        let key_4h = OrderExecutor::tf_leg_key(acc_all.id, Timeframe::H4);
        OrderExecutor::set_tf_qty(&exec.tf_long_qty, &key_1d, 0.2500);
        OrderExecutor::set_tf_qty(&exec.tf_long_qty, &key_4h, 0.1000);

        let other_for_4h =
            OrderExecutor::sum_other_tfs_for_account(&exec.tf_long_qty, acc_all.id, &key_4h);
        assert!((other_for_4h - 0.2500).abs() < 1e-9);

        let close_4h = OrderExecutor::resolve_close_qty(&acc_all, 0.3500, 0.1000, other_for_4h, 4);
        assert!((close_4h - 0.1000).abs() < 1e-9);

        let close_1h_untracked = OrderExecutor::resolve_close_qty(
            &acc_all,
            0.3500,
            0.0,
            OrderExecutor::sum_other_tfs_for_account(
                &exec.tf_long_qty,
                acc_all.id,
                &OrderExecutor::tf_leg_key(acc_all.id, Timeframe::H1),
            ),
            4,
        );
        assert_eq!(close_1h_untracked, 0.0);

        assert!(!OrderExecutor::has_tf_leg_open(
            &acc_all,
            0.3500,
            0.0,
            other_for_4h,
            4
        ));
        assert!(OrderExecutor::has_tf_leg_open(
            &acc_all,
            0.3500,
            0.1000,
            other_for_4h,
            4
        ));

        assert!(!OrderExecutor::price_level_changed(
            Some(100_000.0),
            Some(100_010.0)
        ));
        assert!(OrderExecutor::price_level_changed(
            Some(100_000.0),
            Some(100_100.0)
        ));
        assert!(OrderExecutor::price_level_changed(None, Some(95_000.0)));
    }

    #[test]
    fn test_multi_tf_btc_usdt_isolation_close_4h_preserves_1d() {
        let exec = OrderExecutor::new().unwrap();
        let acc = BingxAccountConfig {
            id: 42,
            name: "MULTI_TF".to_string(),
            timeframe: "ALL".to_string(),
            api_key: "k".to_string(),
            api_secret: "s".to_string(),
            is_vst: true,
            enabled: true,
            capital_pct: 50.0,
            leverage: 10,
        };

        let key_1d = OrderExecutor::tf_leg_key(acc.id, Timeframe::D1);
        let key_4h = OrderExecutor::tf_leg_key(acc.id, Timeframe::H4);
        OrderExecutor::set_tf_qty(&exec.tf_long_qty, &key_1d, 0.3000);
        OrderExecutor::set_tf_sl_tp(&exec.tf_long_sl_tp, &key_1d, (Some(92_000.0), Some(115_000.0)));
        OrderExecutor::set_tf_qty(&exec.tf_long_qty, &key_4h, 0.1200);
        OrderExecutor::set_tf_sl_tp(&exec.tf_long_sl_tp, &key_4h, (Some(96_000.0), Some(104_000.0)));

        let exchange_long_amt = 0.4200;
        let tracked_4h = OrderExecutor::get_tf_qty(&exec.tf_long_qty, &key_4h);
        let other_4h = OrderExecutor::sum_other_tfs_for_account(&exec.tf_long_qty, acc.id, &key_4h);
        let close_4h_qty =
            OrderExecutor::resolve_close_qty(&acc, exchange_long_amt, tracked_4h, other_4h, 4);
        assert!((close_4h_qty - 0.1200).abs() < 1e-9);

        OrderExecutor::remove_tf_leg(&exec.tf_long_qty, &exec.tf_long_sl_tp, &key_4h);
        assert_eq!(exec.tracked_tf_legs(acc.id, Timeframe::H4), (0.0, 0.0));
        assert_eq!(exec.tracked_tf_legs(acc.id, Timeframe::D1), (0.3000, 0.0));
        assert_eq!(
            OrderExecutor::get_tf_sl_tp(&exec.tf_long_sl_tp, &key_1d),
            Some((Some(92_000.0), Some(115_000.0)))
        );
        assert_eq!(
            OrderExecutor::get_tf_sl_tp(&exec.tf_long_sl_tp, &key_4h),
            None
        );

        let d1_open_ms = 1_700_000_000_000;
        let d1_now_ms = d1_open_ms + Timeframe::D1.duration_millis() + 5_000;
        let h4_open_ms = d1_open_ms + Timeframe::D1.duration_millis();
        let h4_now_ms = h4_open_ms + Timeframe::H4.duration_millis() + 5_000;

        exec.execute_paper_at(
            Timeframe::D1,
            d1_open_ms,
            &HedgeSignal {
                timestamp: d1_open_ms,
                long: HedgeLegAction::open_or_keep(1.0, Some(45_000.0), Some(65_000.0), 1.0),
                short: HedgeLegAction::Hold,
            },
            50_000.0,
            d1_now_ms,
        )
        .unwrap();
        exec.execute_paper_at(
            Timeframe::H4,
            h4_open_ms,
            &HedgeSignal {
                timestamp: h4_open_ms,
                long: HedgeLegAction::open_or_keep(0.5, Some(48_000.0), Some(56_000.0), 1.0),
                short: HedgeLegAction::Hold,
            },
            51_000.0,
            h4_now_ms,
        )
        .unwrap();
        assert_eq!(exec.paper_has_legs(Timeframe::D1), (true, false));
        assert_eq!(exec.paper_has_legs(Timeframe::H4), (true, false));

        let h4_close_ms = h4_open_ms + Timeframe::H4.duration_millis();
        let h4_close_now_ms = h4_close_ms + Timeframe::H4.duration_millis() + 5_000;
        let close_logs = exec
            .execute_paper_at(
                Timeframe::H4,
                h4_close_ms,
                &HedgeSignal::flat(h4_close_ms),
                52_000.0,
                h4_close_now_ms,
            )
            .unwrap();
        assert_eq!(close_logs.len(), 1);
        assert!(close_logs[0].contains("[4H] CLOSE LONG"));
        assert_eq!(exec.paper_has_legs(Timeframe::H4), (false, false));
        assert_eq!(exec.paper_has_legs(Timeframe::D1), (true, false));
    }

    #[test]
    fn test_trailing_sl_tp_update_detection_on_open_or_keep() {
        let exec = OrderExecutor::new().unwrap().with_paper_config(50.0, 4);
        let tf = Timeframe::H4;
        let t0 = 1_700_000_000_000;
        let now0 = t0 + tf.duration_millis() + 5_000;

        let open_sig = HedgeSignal {
            timestamp: t0,
            long: HedgeLegAction::open_or_keep(1.0, Some(48_000.0), Some(60_000.0), 1.0),
            short: HedgeLegAction::open_or_keep(1.0, Some(54_000.0), Some(42_000.0), 1.0),
        };
        let open_logs = exec
            .execute_paper_at(tf, t0, &open_sig, 50_000.0, now0)
            .unwrap();
        assert_eq!(open_logs.len(), 2);
        assert_eq!(exec.paper_has_legs(tf), (true, true));

        let t1 = t0 + tf.duration_millis();
        let now1 = t1 + tf.duration_millis() + 5_000;
        let trail_sig = HedgeSignal {
            timestamp: t1,
            long: HedgeLegAction::open_or_keep(1.0, Some(51_500.0), Some(62_000.0), 1.0),
            short: HedgeLegAction::open_or_keep(1.0, Some(51_800.0), Some(40_000.0), 1.0),
        };
        let trail_logs = exec
            .execute_paper_candle_at(
                tf,
                t1,
                &trail_sig,
                51_650.0,
                50_500.0,
                51_600.0,
                50.0,
                4,
                now1,
            )
            .unwrap();
        assert!(trail_logs.is_empty());
        assert_eq!(exec.paper_has_legs(tf), (true, true));

        let t2 = t1 + tf.duration_millis();
        let now2 = t2 + tf.duration_millis() + 5_000;
        let hold_sig = HedgeSignal {
            timestamp: t2,
            long: HedgeLegAction::Hold,
            short: HedgeLegAction::Hold,
        };
        let hit_long_sl = exec
            .execute_paper_candle_at(
                tf,
                t2,
                &hold_sig,
                51_700.0,
                51_400.0,
                51_600.0,
                50.0,
                4,
                now2,
            )
            .unwrap();
        assert!(hit_long_sl.iter().any(|l| l.contains("SL LONG") && l.contains("51500.00")));
        assert_eq!(exec.paper_has_legs(tf), (false, true));

        let t3 = t2 + tf.duration_millis();
        let now3 = t3 + tf.duration_millis() + 5_000;
        let hit_short_sl = exec
            .execute_paper_candle_at(
                tf,
                t3,
                &hold_sig,
                51_900.0,
                51_000.0,
                51_200.0,
                50.0,
                4,
                now3,
            )
            .unwrap();
        assert!(hit_short_sl.iter().any(|l| l.contains("SL SHORT") && l.contains("51800.00")));
        assert_eq!(exec.paper_has_legs(tf), (false, false));

        let key = OrderExecutor::tf_leg_key(99, tf);
        OrderExecutor::set_tf_sl_tp(&exec.tf_long_sl_tp, &key, (Some(48_000.0), Some(60_000.0)));
        let prev = OrderExecutor::get_tf_sl_tp(&exec.tf_long_sl_tp, &key).unwrap();
        assert!(!OrderExecutor::price_level_changed(prev.0, Some(48_010.0)));
        assert!(OrderExecutor::price_level_changed(prev.0, Some(49_000.0)));
        assert!(OrderExecutor::price_level_changed(prev.1, Some(62_000.0)));
    }

    #[test]
    fn test_execute_paper_at_leverage_capital_pct_and_intracandle_hl_sl_tp() {
        let exec = OrderExecutor::new().unwrap().with_paper_config(25.0, 5);
        let tf = Timeframe::H4;
        let t0 = 1_700_000_000_000;
        let now0 = t0 + tf.duration_millis() + 5_000;

        let open_sig = HedgeSignal {
            timestamp: t0,
            long: HedgeLegAction::open_or_keep(1.0, Some(48_000.0), Some(54_000.0), 1.0),
            short: HedgeLegAction::Hold,
        };
        let logs = exec
            .execute_paper_at(tf, t0, &open_sig, 50_000.0, now0)
            .unwrap();
        assert_eq!(logs.len(), 1);
        assert!(logs[0].contains("qty=0.2500"));
        assert!(logs[0].contains("lev=5x"));
        assert!((exec.paper_available_margin() - 7_500.0).abs() < 1e-6);

        let t1 = t0 + tf.duration_millis();
        let now1 = t1 + tf.duration_millis() + 5_000;
        let hold_sig = HedgeSignal {
            timestamp: t1,
            long: HedgeLegAction::Hold,
            short: HedgeLegAction::Hold,
        };
        let logs_sl = exec
            .execute_paper_candle_at(
                tf,
                t1,
                &hold_sig,
                50_500.0,
                47_900.0,
                49_500.0,
                25.0,
                5,
                now1,
            )
            .unwrap();
        assert_eq!(logs_sl.len(), 1);
        assert!(logs_sl[0].contains("SL LONG"));
        assert!(logs_sl[0].contains("48000.00"));
        assert_eq!(exec.paper_has_legs(tf), (false, false));

        let t2 = t1 + tf.duration_millis();
        let now2 = t2 + tf.duration_millis() + 5_000;
        let open_short = HedgeSignal {
            timestamp: t2,
            long: HedgeLegAction::Hold,
            short: HedgeLegAction::open_or_keep(1.0, Some(52_000.0), Some(46_000.0), 1.0),
        };
        exec.execute_paper_at(tf, t2, &open_short, 50_000.0, now2)
            .unwrap();
        assert_eq!(exec.paper_has_legs(tf), (false, true));

        let t3 = t2 + tf.duration_millis();
        let now3 = t3 + tf.duration_millis() + 5_000;
        let logs_tp = exec
            .execute_paper_candle_at(
                tf,
                t3,
                &hold_sig,
                50_200.0,
                45_900.0,
                49_000.0,
                25.0,
                5,
                now3,
            )
            .unwrap();
        assert_eq!(logs_tp.len(), 1);
        assert!(logs_tp[0].contains("TP SHORT"));
        assert!(logs_tp[0].contains("46000.00"));
        assert_eq!(exec.paper_has_legs(tf), (false, false));
    }

    fn make_order_record(
        order_id: &str,
        cid: &str,
        pos_side: &str,
        side: &str,
        status: &str,
        executed_qty: f64,
        update_time: i64,
    ) -> BingxOrderRecord {
        BingxOrderRecord {
            order_id: order_id.to_string(),
            client_order_id: cid.to_string(),
            symbol: "BTC-USDT".to_string(),
            position_side: pos_side.to_string(),
            side: side.to_string(),
            status: status.to_string(),
            executed_qty,
            avg_price: 95_000.0,
            update_time,
        }
    }

    #[test]
    fn test_reconstruct_tf_net_quantities_and_has_tf_legs_open() {
        let exec = OrderExecutor::new().unwrap();
        let tfs = [Timeframe::D1, Timeframe::H4, Timeframe::H1, Timeframe::M15];
        let orders = vec![
            make_order_record("1", "GBT-1D-1000-CL-7", "LONG", "SELL", "FILLED", 0.20, 100),
            make_order_record("2", "GBT-1D-2000-OL-7", "LONG", "BUY", "FILLED", 0.25, 200),
            make_order_record("3", "GBT-4H-2100-OL-7", "LONG", "BUY", "FILLED", 0.12, 210),
            make_order_record("4", "gbt-4h-2200-sl-l-7", "LONG", "SELL", "FILLED", 0.12, 220),
            make_order_record("5", "GBT-1H-2300-OS-7", "SHORT", "SELL", "FILLED", 0.08, 230),
            make_order_record("6", "gbt-15m-2400-ol-7", "LONG", "BUY", "CANCELED", 0.05, 240),
            make_order_record("7", "gbt-15m-2500-os-7", "SHORT", "SELL", "PARTIALLY_FILLED", 0.04, 250),
        ];

        exec.apply_reconstructed_tf_quantities(7, &orders, &tfs, 0.25, 0.10);

        assert_eq!(exec.tracked_tf_legs(7, Timeframe::D1), (0.25, 0.0));
        assert_eq!(exec.tracked_tf_legs(7, Timeframe::H4), (0.0, 0.0));
        assert_eq!(exec.tracked_tf_legs(7, Timeframe::H1), (0.0, 0.08));
        assert_eq!(exec.tracked_tf_legs(7, Timeframe::M15), (0.0, 0.04));

        assert_eq!(exec.has_tf_legs_open(7, "1D", true, true), (true, false));
        assert_eq!(exec.has_tf_legs_open(7, "1d", false, true), (false, false));
        assert_eq!(exec.has_tf_legs_open(7, "4H", true, true), (false, false));
        assert_eq!(exec.has_tf_legs_open(7, "1H", true, true), (false, true));
        assert_eq!(exec.has_tf_legs_open(7, "15M", true, true), (false, true));

        exec.apply_reconstructed_tf_quantities(7, &orders, &tfs, 0.0, 0.05);
        assert_eq!(exec.tracked_tf_legs(7, Timeframe::D1), (0.0, 0.0));
        assert_eq!(exec.tracked_tf_legs(7, Timeframe::H1), (0.0, 0.05));
        assert_eq!(exec.tracked_tf_legs(7, Timeframe::M15), (0.0, 0.04));
    }

    #[test]
    fn test_reconcile_from_orders_all_tfs_no_cross_tf_collision() {
        let exec = OrderExecutor::new().unwrap();
        let tfs = [Timeframe::D1, Timeframe::H4, Timeframe::H1, Timeframe::M15];
        let orders = vec![
            make_order_record("10", "gbt-1d-1000-ol-9", "LONG", "BUY", "FILLED", 0.30, 100),
            make_order_record("11", "gbt-1d-1100-os-9", "SHORT", "SELL", "FILLED", 0.10, 110),
            make_order_record("12", "gbt-1d-1200-cs-9", "SHORT", "BUY", "FILLED", 0.10, 120),
            make_order_record("13", "gbt-4h-1300-ol-9", "LONG", "BUY", "FILLED", 0.15, 130),
            make_order_record("14", "gbt-4h-1400-os-9", "SHORT", "SELL", "FILLED", 0.09, 140),
            make_order_record("15", "gbt-1h-1500-ol-9", "LONG", "BUY", "FILLED", 0.07, 150),
            make_order_record("16", "gbt-1h-1600-cl-9", "LONG", "SELL", "FILLED", 0.07, 160),
            make_order_record("17", "gbt-15m-1700-os-9", "SHORT", "SELL", "FILLED", 0.05, 170),
            make_order_record("18", "gbt-15m-1800-ol-9", "LONG", "BUY", "FILLED", 0.03, 180),
        ];

        exec.reconcile_from_orders(9, &orders, &tfs, 0.48, 0.14);

        assert_eq!(exec.tracked_tf_legs(9, Timeframe::D1), (0.30, 0.0));
        assert_eq!(exec.tracked_tf_legs(9, Timeframe::H4), (0.15, 0.09));
        assert_eq!(exec.tracked_tf_legs(9, Timeframe::H1), (0.0, 0.0));
        assert_eq!(exec.tracked_tf_legs(9, Timeframe::M15), (0.03, 0.05));

        assert_eq!(exec.has_tf_legs_open(9, "1D", true, true), (true, false));
        assert_eq!(exec.has_tf_legs_open(9, "4H", true, true), (true, true));
        assert_eq!(exec.has_tf_legs_open(9, "1H", true, true), (false, false));
        assert_eq!(exec.has_tf_legs_open(9, "15M", true, true), (true, true));
        assert_eq!(exec.has_tf_legs_open(9, "15M", false, true), (false, true));
    }

    #[test]
    fn test_reconcile_preserves_slow_tf_outside_recent_200_orders() {
        let exec = OrderExecutor::new().unwrap();
        let tfs = [Timeframe::D1, Timeframe::H4, Timeframe::H1, Timeframe::M15];
        let key_1d = OrderExecutor::tf_leg_key(11, Timeframe::D1);
        let key_4h = OrderExecutor::tf_leg_key(11, Timeframe::H4);
        let key_15m = OrderExecutor::tf_leg_key(11, Timeframe::M15);

        OrderExecutor::set_tf_qty(&exec.tf_long_qty, &key_1d, 0.30);
        OrderExecutor::set_tf_sl_tp(&exec.tf_long_sl_tp, &key_1d, (Some(90_000.0), Some(110_000.0)));
        OrderExecutor::set_tf_qty(&exec.tf_short_qty, &key_4h, 0.12);
        OrderExecutor::set_tf_sl_tp(&exec.tf_short_sl_tp, &key_4h, (Some(99_000.0), Some(88_000.0)));
        OrderExecutor::set_tf_qty(&exec.tf_long_qty, &key_15m, 0.05);

        let recent_orders = vec![make_order_record(
            "201",
            "gbt-15m-2000-ol-11",
            "LONG",
            "BUY",
            "FILLED",
            0.04,
            2000,
        )];

        exec.reconcile_from_orders(11, &recent_orders, &tfs, 0.34, 0.12);

        assert_eq!(exec.tracked_tf_legs(11, Timeframe::D1), (0.30, 0.0));
        assert_eq!(exec.tracked_tf_legs(11, Timeframe::H4), (0.0, 0.12));
        assert_eq!(exec.tracked_tf_legs(11, Timeframe::M15), (0.04, 0.0));
        assert_eq!(
            OrderExecutor::get_tf_sl_tp(&exec.tf_long_sl_tp, &key_1d),
            Some((Some(90_000.0), Some(110_000.0)))
        );
        assert_eq!(
            OrderExecutor::get_tf_sl_tp(&exec.tf_short_sl_tp, &key_4h),
            Some((Some(99_000.0), Some(88_000.0)))
        );

        let closed_1d_orders = vec![make_order_record(
            "202",
            "gbt-1d-2100-cl-11",
            "LONG",
            "SELL",
            "FILLED",
            0.30,
            2100,
        )];
        exec.reconcile_from_orders(11, &closed_1d_orders, &tfs, 0.05, 0.0);
        assert_eq!(exec.tracked_tf_legs(11, Timeframe::D1), (0.0, 0.0));
        assert_eq!(exec.tracked_tf_legs(11, Timeframe::H4), (0.0, 0.0));
    }
}
