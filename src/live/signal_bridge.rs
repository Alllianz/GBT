use chrono::Utc;
use rusqlite::Connection;
use crate::backtest::Strategy;
use crate::features::{D1FeatureMatrix, H1FeatureMatrix, H4FeatureMatrix, M15FeatureMatrix};
use crate::models::{TreeBoostHedgeConfig, TreeBoostPersistence, TreeBoostStrategy};
use crate::types::{HedgeSignal, Kline, Timeframe};

pub struct SignalBridge {
    timeframe: Timeframe,
    strategy: TreeBoostStrategy,
    hedge_cfg: TreeBoostHedgeConfig,
    last_evaluated_ts: i64,
    prev_has_long: bool,
    prev_has_short: bool,
    history: Vec<Kline>,
    pending_eval: Option<(i64, HedgeSignal, f64, bool, bool)>,
}

impl SignalBridge {
    pub fn new(tf: Timeframe) -> Result<Self, String> {
        let (model, secondary, meta) = TreeBoostPersistence::load_with_ensemble(tf)?;
        let mut strategy = TreeBoostStrategy::new(model)
            .with_timeframe(Some(tf))
            .with_hedge_config(meta.hedge_config);
        if let Some(sec_model) = secondary {
            strategy = strategy.with_secondary_model(sec_model, meta.primary_weight);
        }
        Ok(Self {
            timeframe: tf,
            strategy,
            hedge_cfg: meta.hedge_config,
            last_evaluated_ts: 0,
            prev_has_long: false,
            prev_has_short: false,
            history: Vec::new(),
            pending_eval: None,
        })
    }

    pub fn from_parts(
        tf: Timeframe,
        strategy: TreeBoostStrategy,
        hedge_cfg: TreeBoostHedgeConfig,
    ) -> Self {
        Self {
            timeframe: tf,
            strategy,
            hedge_cfg,
            last_evaluated_ts: 0,
            prev_has_long: false,
            prev_has_short: false,
            history: Vec::new(),
            pending_eval: None,
        }
    }

    pub fn timeframe(&self) -> Timeframe {
        self.timeframe
    }

    pub fn hedge_cfg(&self) -> TreeBoostHedgeConfig {
        self.hedge_cfg
    }

    pub fn last_evaluated_ts(&self) -> i64 {
        self.last_evaluated_ts
    }

    pub fn required_warmup_bars(&self) -> usize {
        let feature_warmup = match self.timeframe {
            Timeframe::D1 => D1FeatureMatrix::WARMUP_BARS,
            Timeframe::H4 => H4FeatureMatrix::WARMUP_BARS,
            Timeframe::H1 => H1FeatureMatrix::WARMUP_BARS,
            Timeframe::M15 => M15FeatureMatrix::WARMUP_BARS,
            _ => 60,
        };
        feature_warmup.max(self.hedge_cfg.macro_ema_window.unwrap_or(0))
    }

    pub fn evaluate_closed_candle(
        &mut self,
        _conn: &Connection,
        klines: &[Kline],
        has_long: bool,
        has_short: bool,
    ) -> Result<Option<(i64, HedgeSignal, f64)>, String> {
        self.evaluate_closed_candle_at(klines, has_long, has_short, Utc::now().timestamp_millis())
    }

    pub fn evaluate_closed_candle_at(
        &mut self,
        klines: &[Kline],
        has_long: bool,
        has_short: bool,
        now_ms: i64,
    ) -> Result<Option<(i64, HedgeSignal, f64)>, String> {
        self.evaluate_closed_candle_inner(klines, has_long, has_short, now_ms, true)
    }

    pub fn evaluate_closed_candle_pending_at(
        &mut self,
        klines: &[Kline],
        has_long: bool,
        has_short: bool,
        now_ms: i64,
    ) -> Result<Option<(i64, HedgeSignal, f64)>, String> {
        self.evaluate_closed_candle_inner(klines, has_long, has_short, now_ms, false)
    }

    pub fn commit_evaluated(&mut self, open_time: i64) {
        if let Some((pending_ts, _, _, has_long, has_short)) = &self.pending_eval {
            if *pending_ts == open_time {
                self.last_evaluated_ts = open_time;
                self.prev_has_long = *has_long;
                self.prev_has_short = *has_short;
                self.pending_eval = None;
            }
        }
    }

    fn evaluate_closed_candle_inner(
        &mut self,
        klines: &[Kline],
        has_long: bool,
        has_short: bool,
        now_ms: i64,
        commit: bool,
    ) -> Result<Option<(i64, HedgeSignal, f64)>, String> {
        let Some(last) = klines.last() else {
            return Ok(None);
        };
        let open_time = last.timestamp;
        let tf_ms = self.timeframe.duration_millis();
        let close_time = open_time.saturating_add(tf_ms).saturating_sub(1);
        if close_time > now_ms.saturating_sub(1500) || open_time <= self.last_evaluated_ts {
            return Ok(None);
        }

        if let Some((
            pending_ts,
            ref pending_sig,
            pending_close,
            ref mut pending_long,
            ref mut pending_short,
        )) = self.pending_eval
        {
            if pending_ts == open_time {
                *pending_long = has_long;
                *pending_short = has_short;
                let sig = pending_sig.clone();
                if commit {
                    self.commit_evaluated(open_time);
                }
                return Ok(Some((pending_ts, sig, pending_close)));
            }
        }

        let prev_ts = self
            .pending_eval
            .as_ref()
            .map(|p| p.0)
            .unwrap_or(self.last_evaluated_ts)
            .max(self.last_evaluated_ts);
        let prev_long = self
            .pending_eval
            .as_ref()
            .map(|p| p.3)
            .unwrap_or(self.prev_has_long);
        let prev_short = self
            .pending_eval
            .as_ref()
            .map(|p| p.4)
            .unwrap_or(self.prev_has_short);

        let is_continuous = prev_ts > 0
            && !self.history.is_empty()
            && klines.first().is_some_and(|k| k.timestamp <= prev_ts);

        let signal = if !is_continuous {
            let warmup = self.required_warmup_bars();
            let window_len = warmup.saturating_add(250);
            let start_idx = klines.len().saturating_sub(window_len);
            let slice = &klines[start_idx..];
            let Some(last_idx) = slice.len().checked_sub(1) else {
                return Ok(None);
            };

            self.strategy.clear_cache();
            self.strategy.precompute_predictions(slice)?;

            for idx in 0..last_idx {
                let _ = self.strategy.evaluate_hedge(slice, idx);
            }
            self.strategy.on_warmup_end();
            self.strategy.sync_open_legs(has_long, has_short);
            let sig = self.strategy.evaluate_hedge(slice, last_idx);
            self.history = slice.to_vec();
            sig
        } else {
            if !self.strategy.model().is_trained()
                || self
                    .strategy
                    .secondary_model()
                    .is_some_and(|s| !s.is_trained())
            {
                return Err("Modelo TreeBoost no entrenado".to_string());
            }
            let prev_len = self.history.len();
            let new_start = klines.partition_point(|k| k.timestamp <= prev_ts);
            if new_start >= klines.len() {
                return Ok(None);
            }
            self.history.extend_from_slice(&klines[new_start..]);
            let last_idx = self.history.len() - 1;

            for idx in prev_len..last_idx {
                self.strategy.sync_open_legs(prev_long, prev_short);
                let _ = self.strategy.evaluate_hedge(&self.history, idx);
            }
            self.strategy.sync_open_legs(has_long, has_short);
            self.strategy.evaluate_hedge(&self.history, last_idx)
        };

        if commit {
            self.pending_eval = None;
            self.last_evaluated_ts = open_time;
            self.prev_has_long = has_long;
            self.prev_has_short = has_short;
        } else {
            self.pending_eval = Some((open_time, signal.clone(), last.close, has_long, has_short));
        }

        Ok(Some((open_time, signal, last.close)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ModelConfig, TreeBoostModel};

    fn make_klines(count: usize, tf: Timeframe, start_ts: i64) -> Vec<Kline> {
        let step = tf.duration_millis();
        (0..count)
            .map(|i| {
                let p = 50_000.0 + (i as f64) * 10.0;
                Kline {
                    timestamp: start_ts + (i as i64) * step,
                    open: p,
                    high: p + 25.0,
                    low: p - 25.0,
                    close: p + 5.0,
                    volume: 100.0 + (i as f64),
                }
            })
            .collect()
    }

    #[test]
    fn test_signal_bridge_skips_unclosed_and_duplicate_candles() {
        let tf = Timeframe::H4;
        let step = tf.duration_millis();
        let klines = make_klines(200, tf, 1_700_000_000_000);
        let last_open = klines.last().unwrap().timestamp;
        let last_close = last_open + step - 1;

        let cfg = ModelConfig::for_timeframe(tf);
        let mut model = TreeBoostModel::new(cfg).with_timeframe(Some(tf));
        let f_dim = H4FeatureMatrix::num_features();
        let n_rows = 20;
        let x: Vec<f64> = (0..n_rows * f_dim).map(|i| (i as f64) * 0.01).collect();
        let y: Vec<f64> = (0..n_rows)
            .map(|i| if i % 2 == 0 { 0.01 } else { -0.01 })
            .collect();
        model.train_from_matrix(&x, &y, f_dim).unwrap();
        let hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(tf), true);
        let strat = TreeBoostStrategy::new(model)
            .with_timeframe(Some(tf))
            .with_hedge_config(hedge_cfg);
        let mut bridge = SignalBridge::from_parts(tf, strat, hedge_cfg);

        assert!(bridge
            .evaluate_closed_candle_at(&klines, false, false, last_close + 1000)
            .unwrap()
            .is_none());

        let first = bridge
            .evaluate_closed_candle_at(&klines, false, false, last_close + 1500)
            .unwrap();
        assert!(first.is_some());
        let (ts, _sig, close_px) = first.unwrap();
        assert_eq!(ts, last_open);
        assert!((close_px - klines.last().unwrap().close).abs() < 1e-9);
        assert_eq!(bridge.last_evaluated_ts(), last_open);

        assert!(bridge
            .evaluate_closed_candle_at(&klines, false, false, last_close + 5000)
            .unwrap()
            .is_none());
    }

    #[test]
    fn test_signal_bridge_d1_warmup_and_propagates_precompute_err() {
        let tf = Timeframe::D1;
        let step = tf.duration_millis();
        let klines = make_klines(200, tf, 1_700_000_000_000);
        let last_open = klines.last().unwrap().timestamp;
        let last_close = last_open + step - 1;

        let cfg = ModelConfig::for_timeframe(tf);
        let model = TreeBoostModel::new(cfg).with_timeframe(Some(tf));
        let hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(tf), true);
        let strat = TreeBoostStrategy::new(model)
            .with_timeframe(Some(tf))
            .with_hedge_config(hedge_cfg);
        let mut bridge = SignalBridge::from_parts(tf, strat, hedge_cfg);

        assert_eq!(
            bridge.required_warmup_bars(),
            D1FeatureMatrix::WARMUP_BARS.max(hedge_cfg.macro_ema_window.unwrap_or(0))
        );
        let res = bridge.evaluate_closed_candle_at(&klines, false, false, last_close + 1500);
        assert!(res.is_err());
        assert_eq!(bridge.last_evaluated_ts(), 0);
    }

    #[test]
    fn test_signal_bridge_required_warmup_bars_all_tfs() {
        let cases = [
            (Timeframe::D1, 105),
            (Timeframe::H4, 185),
            (Timeframe::H1, 725),
            (Timeframe::M15, 2900),
        ];
        for (tf, expected) in cases {
            let cfg = ModelConfig::for_timeframe(tf);
            let model = TreeBoostModel::new(cfg).with_timeframe(Some(tf));
            let hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(tf), true);
            let strat = TreeBoostStrategy::new(model)
                .with_timeframe(Some(tf))
                .with_hedge_config(hedge_cfg);
            let bridge = SignalBridge::from_parts(tf, strat, hedge_cfg);
            assert_eq!(bridge.required_warmup_bars(), expected);
        }
    }

    #[test]
    fn test_signal_bridge_incremental_no_phantom_cooldown_on_closed_exchange() {
        use crate::types::HedgeLegAction;

        let tf = Timeframe::D1;
        let step = tf.duration_millis();
        let total = 365;
        let klines = make_klines(total, tf, 1_700_000_000_000);

        let mut cfg = ModelConfig::for_timeframe(tf);
        cfg.set_thresholds(0.0001, -0.0001);
        let mut model = TreeBoostModel::new(cfg).with_timeframe(Some(tf));
        let f_dim = D1FeatureMatrix::num_features();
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
        let mut bridge = SignalBridge::from_parts(tf, strat, hedge_cfg);

        let w1_end = 356;
        let k1 = &klines[..w1_end];
        let close1 = k1.last().unwrap().timestamp + step - 1;
        let out1 = bridge
            .evaluate_closed_candle_at(k1, false, false, close1 + 1500)
            .unwrap()
            .unwrap();
        assert!(matches!(out1.1.long, HedgeLegAction::OpenOrKeep { .. }));

        let k2 = &klines[1..w1_end + 1];
        let close2 = k2.last().unwrap().timestamp + step - 1;
        let out2 = bridge
            .evaluate_closed_candle_at(k2, true, false, close2 + 1500)
            .unwrap()
            .unwrap();
        assert!(matches!(out2.1.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(out2.0, k2.last().unwrap().timestamp);

        let k3 = &klines[2..w1_end + 2];
        let close3 = k3.last().unwrap().timestamp + step - 1;
        let out3 = bridge
            .evaluate_closed_candle_at(k3, false, false, close3 + 1500)
            .unwrap()
            .unwrap();
        assert!(matches!(out3.1.long, HedgeLegAction::Close));
        assert_eq!(out3.0, k3.last().unwrap().timestamp);
    }

    #[test]
    fn test_signal_bridge_no_phantom_cooldowns_when_exchange_state_unchanged() {
        use crate::types::HedgeLegAction;

        let tf = Timeframe::D1;
        let step = tf.duration_millis();
        let total = 380;
        let klines = make_klines(total, tf, 1_700_000_000_000);

        let train_d1_model = || {
            let mut cfg = ModelConfig::for_timeframe(tf);
            cfg.set_thresholds(0.0001, -0.0001);
            let mut m = TreeBoostModel::new(cfg).with_timeframe(Some(tf));
            let f_dim = D1FeatureMatrix::num_features();
            let n_rows = 30;
            let x: Vec<f64> = (0..n_rows * f_dim).map(|i| (i as f64) * 0.01).collect();
            let y: Vec<f64> = vec![0.02; n_rows];
            m.train_from_matrix(&x, &y, f_dim).unwrap();
            m
        };

        let mut hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(tf), false);
        hedge_cfg.primary_cooldown_bars = 5;
        hedge_cfg.mr_cooldown_bars = 5;
        hedge_cfg.macro_ema_window = None;
        hedge_cfg.primary_min_ker = None;
        let strat = TreeBoostStrategy::new(train_d1_model())
            .with_timeframe(Some(tf))
            .with_hedge_config(hedge_cfg);
        let mut bridge = SignalBridge::from_parts(tf, strat, hedge_cfg);
        assert_eq!(bridge.required_warmup_bars(), 105);

        let w1_end = 356;
        let k1 = &klines[..w1_end];
        let close1 = k1.last().unwrap().timestamp + step - 1;
        let out1 = bridge
            .evaluate_closed_candle_at(k1, false, false, close1 + 1500)
            .unwrap()
            .unwrap();
        assert!(matches!(out1.1.long, HedgeLegAction::OpenOrKeep { .. }));

        for offset in 1..=7 {
            let k_seq = &klines[offset..w1_end + offset];
            let close_seq = k_seq.last().unwrap().timestamp + step - 1;
            let out_seq = bridge
                .evaluate_closed_candle_at(k_seq, true, false, close_seq + 1500)
                .unwrap()
                .unwrap();
            assert!(matches!(out_seq.1.long, HedgeLegAction::OpenOrKeep { .. }));
            assert_eq!(out_seq.0, k_seq.last().unwrap().timestamp);
        }

        let mut flat_klines = make_klines(total, tf, 1_700_000_000_000);
        for (idx, k) in flat_klines[..362].iter_mut().enumerate() {
            let base = 50_000.0 + if idx % 2 == 0 { 400.0 } else { -400.0 };
            k.open = base;
            k.high = base + 50.0;
            k.low = base - 50.0;
            k.close = base;
        }
        for idx in 362..total {
            let base = 50_000.0 + ((idx - 361) as f64) * 500.0;
            flat_klines[idx].open = base - 200.0;
            flat_klines[idx].high = base + 50.0;
            flat_klines[idx].low = base - 250.0;
            flat_klines[idx].close = base;
        }

        let mut ker_cfg = hedge_cfg;
        ker_cfg.primary_min_ker = Some(0.5);
        ker_cfg.ker_window = Some(5);
        let strat_flat = TreeBoostStrategy::new(train_d1_model())
            .with_timeframe(Some(tf))
            .with_hedge_config(ker_cfg);
        let mut bridge_flat = SignalBridge::from_parts(tf, strat_flat, ker_cfg);

        for end in 358..=362 {
            let k_seq = &flat_klines[..end];
            let close_seq = k_seq.last().unwrap().timestamp + step - 1;
            let out = bridge_flat
                .evaluate_closed_candle_at(k_seq, false, false, close_seq + 1500)
                .unwrap()
                .unwrap();
            assert!(matches!(out.1.long, HedgeLegAction::Close));
        }

        let mut entered = false;
        for end in 363..=368 {
            let k_seq = &flat_klines[..end];
            let close_seq = k_seq.last().unwrap().timestamp + step - 1;
            let out = bridge_flat
                .evaluate_closed_candle_at(k_seq, false, false, close_seq + 1500)
                .unwrap()
                .unwrap();
            if matches!(out.1.long, HedgeLegAction::OpenOrKeep { .. }) {
                entered = true;
                break;
            }
        }
        assert!(entered);
    }

    #[test]
    fn test_signal_bridge_deferred_commit_allows_retry_without_advancing_ts() {
        let tf = Timeframe::H4;
        let step = tf.duration_millis();
        let klines = make_klines(210, tf, 1_700_000_000_000);
        let k1 = &klines[..200];
        let ts1 = k1.last().unwrap().timestamp;
        let close1 = ts1 + step - 1;

        let mut cfg = ModelConfig::for_timeframe(tf);
        cfg.set_thresholds(0.0001, -0.0001);
        let mut model = TreeBoostModel::new(cfg).with_timeframe(Some(tf));
        let f_dim = H4FeatureMatrix::num_features();
        let n_rows = 20;
        let x: Vec<f64> = (0..n_rows * f_dim).map(|i| (i as f64) * 0.01).collect();
        let y: Vec<f64> = vec![0.02; n_rows];
        model.train_from_matrix(&x, &y, f_dim).unwrap();
        let hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(tf), false);
        let strat = TreeBoostStrategy::new(model)
            .with_timeframe(Some(tf))
            .with_hedge_config(hedge_cfg);
        let mut bridge = SignalBridge::from_parts(tf, strat, hedge_cfg);

        let first = bridge
            .evaluate_closed_candle_pending_at(k1, false, false, close1 + 2_000)
            .unwrap()
            .unwrap();
        assert_eq!(first.0, ts1);
        assert_eq!(bridge.last_evaluated_ts(), 0);

        let retry = bridge
            .evaluate_closed_candle_pending_at(k1, false, false, close1 + 10_000)
            .unwrap()
            .unwrap();
        assert_eq!(retry.0, ts1);
        assert_eq!(bridge.last_evaluated_ts(), 0);

        bridge.commit_evaluated(ts1);
        assert_eq!(bridge.last_evaluated_ts(), ts1);
        assert!(bridge
            .evaluate_closed_candle_pending_at(k1, true, false, close1 + 15_000)
            .unwrap()
            .is_none());

        let k2 = &klines[..201];
        let ts2 = k2.last().unwrap().timestamp;
        let close2 = ts2 + step - 1;
        let second = bridge
            .evaluate_closed_candle_pending_at(k2, true, false, close2 + 2_000)
            .unwrap()
            .unwrap();
        assert_eq!(second.0, ts2);
        assert_eq!(bridge.last_evaluated_ts(), ts1);
        bridge.commit_evaluated(ts2);
        assert_eq!(bridge.last_evaluated_ts(), ts2);
    }

    #[test]
    fn test_signal_bridge_ensemble_continuous_incremental_and_precompute() {
        use crate::types::HedgeLegAction;

        let tf = Timeframe::D1;
        let step = tf.duration_millis();
        let total = 370;
        let klines = make_klines(total, tf, 1_700_000_000_000);

        let f_dim = D1FeatureMatrix::num_features();
        let n_rows = 30;
        let x: Vec<f64> = (0..n_rows * f_dim).map(|i| (i as f64) * 0.01).collect();
        let y_pos: Vec<f64> = vec![0.02; n_rows];

        let mut cfg_p = ModelConfig::for_timeframe(tf);
        cfg_p.set_thresholds(0.0001, -0.0001);
        let mut primary = TreeBoostModel::new(cfg_p).with_timeframe(Some(tf));
        primary.train_from_matrix(&x, &y_pos, f_dim).unwrap();

        let mut cfg_s = ModelConfig::for_timeframe(tf);
        cfg_s.set_thresholds(0.0001, -0.0001);
        let mut secondary = TreeBoostModel::new(cfg_s).with_timeframe(Some(tf));
        secondary.train_from_matrix(&x, &y_pos, f_dim).unwrap();

        let mut hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(tf), false);
        hedge_cfg.macro_ema_window = None;
        hedge_cfg.primary_min_ker = None;
        let strat = TreeBoostStrategy::new(primary)
            .with_timeframe(Some(tf))
            .with_hedge_config(hedge_cfg)
            .with_secondary_model(secondary, 0.50);
        let mut bridge = SignalBridge::from_parts(tf, strat, hedge_cfg);

        let k1 = &klines[..360];
        let close1 = k1.last().unwrap().timestamp + step - 1;
        let out1 = bridge
            .evaluate_closed_candle_at(k1, false, false, close1 + 1500)
            .unwrap()
            .unwrap();
        assert!(matches!(out1.1.long, HedgeLegAction::OpenOrKeep { .. }));

        let k2 = &klines[..362];
        let close2 = k2.last().unwrap().timestamp + step - 1;
        let out2 = bridge
            .evaluate_closed_candle_at(k2, true, false, close2 + 1500)
            .unwrap()
            .unwrap();
        assert!(matches!(out2.1.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(out2.0, k2.last().unwrap().timestamp);
    }
}
