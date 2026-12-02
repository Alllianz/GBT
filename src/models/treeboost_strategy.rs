use crate::backtest::Strategy;
use crate::features::{
    D1FeatureMatrix, FeatureMatrix, H1FeatureMatrix, H4FeatureMatrix, M15FeatureMatrix,
};
use crate::types::{
    HedgeLegAction, HedgeSignal, Kline, Signal, SignalDirection, Timeframe, TradeRegime,
};
use super::treeboost_hedge_config::TreeBoostHedgeConfig;
use super::treeboost_model::TreeBoostModel;
use super::treeboost_mr_indicators::TreeBoostMrIndicators;
use super::treeboost_signal_decision::{
    build_vol_scaled_primary_hedge_signal_with_atr, clamp_signal_max_sl,
    compute_vol_target_multiplier_bounded, TreeBoostSignalDecision,
};

pub struct TreeBoostStrategy {
    name: String,
    model: TreeBoostModel,
    secondary_model: Option<TreeBoostModel>,
    primary_weight: f64,
    cached_predictions: Option<Vec<f64>>,
    decision: TreeBoostSignalDecision,
    timeframe: Option<Timeframe>,
    hedge_config: TreeBoostHedgeConfig,
    hedge_long_active: bool,
    hedge_short_active: bool,
    primary_cooldown_left: usize,
    mr_cooldown_left: usize,
    last_eval_idx: Option<usize>,
    last_eval_signal: Option<Signal>,
    last_hedge_idx: Option<usize>,
    last_hedge_signal: Option<HedgeSignal>,
    macro_ema_value: Option<f64>,
    macro_ema_last_idx: Option<usize>,
}

impl TreeBoostStrategy {
    pub fn new(model: TreeBoostModel) -> Self {
        let timeframe = model.timeframe();
        let hedge_config = TreeBoostHedgeConfig::for_timeframe(timeframe, false);
        Self {
            name: "TreeBoost_GBDT_Strategy".to_string(),
            model,
            secondary_model: None,
            primary_weight: 1.0,
            cached_predictions: None,
            decision: TreeBoostSignalDecision::new(),
            timeframe,
            hedge_config,
            hedge_long_active: false,
            hedge_short_active: false,
            primary_cooldown_left: 0,
            mr_cooldown_left: 0,
            last_eval_idx: None,
            last_eval_signal: None,
            last_hedge_idx: None,
            last_hedge_signal: None,
            macro_ema_value: None,
            macro_ema_last_idx: None,
        }
    }

    pub fn with_secondary_model(mut self, secondary: TreeBoostModel, primary_weight: f64) -> Self {
        self.secondary_model = Some(secondary);
        self.primary_weight = if primary_weight.is_finite() {
            primary_weight.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.clear_cache();
        self
    }

    pub fn secondary_model(&self) -> Option<&TreeBoostModel> {
        self.secondary_model.as_ref()
    }

    pub fn primary_weight(&self) -> f64 {
        self.primary_weight
    }

    pub fn with_timeframe(mut self, timeframe: Option<Timeframe>) -> Self {
        self.timeframe = timeframe;
        self.hedge_config = TreeBoostHedgeConfig::for_timeframe(timeframe, self.hedge_config.enabled);
        self
    }

    pub fn with_hedge_enabled(mut self, enabled: bool) -> Self {
        self.hedge_config = TreeBoostHedgeConfig::for_timeframe(self.timeframe, enabled);
        self
    }

    pub fn with_hedge_config(mut self, hedge_config: TreeBoostHedgeConfig) -> Self {
        self.hedge_config = hedge_config;
        self
    }

    pub fn set_hedge_config(&mut self, hedge_config: TreeBoostHedgeConfig) {
        self.hedge_config = hedge_config;
        self.reset_runtime_state();
    }

    pub fn hedge_config(&self) -> TreeBoostHedgeConfig {
        self.hedge_config
    }

    pub fn model(&self) -> &TreeBoostModel {
        &self.model
    }

    pub fn timeframe(&self) -> Option<Timeframe> {
        self.timeframe
    }

    pub fn last_direction(&self) -> SignalDirection {
        self.decision.last_direction()
    }

    pub fn set_cached_predictions(&mut self, preds: Vec<f64>) {
        self.cached_predictions = Some(preds);
        self.reset_runtime_state();
    }

    pub fn precompute_predictions(&mut self, history: &[Kline]) -> Result<(), String> {
        let preds = if let Some(ref sec) = self.secondary_model {
            let p_preds = self.model.predict_batch(history)?;
            let s_preds = sec.predict_batch(history)?;
            if p_preds.len() != s_preds.len() {
                return Err(format!(
                    "Longitudes incompatibles en ensemble: {} vs {}",
                    p_preds.len(),
                    s_preds.len()
                ));
            }
            let w = self.primary_weight;
            p_preds
                .into_iter()
                .zip(s_preds)
                .map(|(a, b)| w * a + (1.0 - w) * b)
                .collect()
        } else {
            self.model.predict_batch(history)?
        };
        self.set_cached_predictions(preds);
        Ok(())
    }

    pub fn clear_cache(&mut self) {
        self.cached_predictions = None;
        self.reset_runtime_state();
    }

    pub fn on_warmup_end(&mut self) {
        self.decision.reset();
        self.primary_cooldown_left = 0;
        self.mr_cooldown_left = 0;
        self.hedge_long_active = false;
        self.hedge_short_active = false;
        self.last_eval_idx = None;
        self.last_eval_signal = None;
        self.last_hedge_idx = None;
        self.last_hedge_signal = None;
    }

    fn reset_runtime_state(&mut self) {
        self.decision.reset();
        self.hedge_long_active = false;
        self.hedge_short_active = false;
        self.primary_cooldown_left = 0;
        self.mr_cooldown_left = 0;
        self.last_eval_idx = None;
        self.last_eval_signal = None;
        self.last_hedge_idx = None;
        self.last_hedge_signal = None;
        self.macro_ema_value = None;
        self.macro_ema_last_idx = None;
    }

    fn warmup_bars(&self) -> usize {
        match self.timeframe {
            Some(Timeframe::D1) => D1FeatureMatrix::WARMUP_BARS,
            Some(Timeframe::H4) => H4FeatureMatrix::WARMUP_BARS,
            Some(Timeframe::H1) => H1FeatureMatrix::WARMUP_BARS,
            Some(Timeframe::M15) => M15FeatureMatrix::WARMUP_BARS,
            _ => 35,
        }
    }

    fn update_macro_ema(&mut self, history: &[Kline], current_idx: usize) -> Option<f64> {
        let w = self.hedge_config.macro_ema_window.filter(|&w| w > 0)?;
        if current_idx >= history.len() {
            return None;
        }
        if current_idx == 0 || self.macro_ema_last_idx.is_some_and(|p| current_idx < p) {
            self.macro_ema_value = None;
            self.macro_ema_last_idx = None;
        }
        if self.macro_ema_last_idx == Some(current_idx) {
            return self.macro_ema_value;
        }
        let alpha = 2.0 / (w as f64 + 1.0);
        let (mut ema, start_idx) = match (self.macro_ema_last_idx, self.macro_ema_value) {
            (Some(last), Some(prev_ema)) if last < current_idx => (prev_ema, last + 1),
            _ => {
                let c0 = history[0].close;
                if !c0.is_finite() || c0 <= 0.0 {
                    return None;
                }
                (c0, 1)
            }
        };
        for k in start_idx..=current_idx {
            let c = history[k].close;
            if c.is_finite() && c > 0.0 {
                ema = alpha * c + (1.0 - alpha) * ema;
            }
        }
        if !ema.is_finite() {
            return None;
        }
        self.macro_ema_value = Some(ema);
        self.macro_ema_last_idx = Some(current_idx);
        Some(ema)
    }

    fn is_counter_macro(
        &self,
        dir: SignalDirection,
        close: f64,
        current_idx: usize,
        macro_ema: Option<f64>,
    ) -> bool {
        let (Some(w), Some(_mult), Some(ema)) = (
            self.hedge_config.macro_ema_window,
            self.hedge_config.counter_macro_size_mult,
            macro_ema,
        ) else {
            return false;
        };
        if current_idx < w || !close.is_finite() || !ema.is_finite() {
            return false;
        }
        (dir == SignalDirection::Long && close < ema)
            || (dir == SignalDirection::Short && close > ema)
    }

    fn effective_long_threshold(
        &self,
        base_long_th: f64,
        close: f64,
        current_idx: usize,
        macro_ema: Option<f64>,
    ) -> f64 {
        match (
            self.hedge_config.macro_ema_window,
            macro_ema,
            self.hedge_config.bull_long_th_scale,
        ) {
            (Some(w), Some(ema), Some(scale))
                if current_idx >= w
                    && close.is_finite()
                    && ema.is_finite()
                    && scale.is_finite()
                    && scale > 0.0
                    && close > ema =>
            {
                base_long_th * scale
            }
            _ => base_long_th,
        }
    }

    fn effective_short_threshold(
        &self,
        base_short_th: f64,
        close: f64,
        current_idx: usize,
        macro_ema: Option<f64>,
    ) -> f64 {
        match (
            self.hedge_config.macro_ema_window,
            macro_ema,
            self.hedge_config.bear_short_th_scale,
        ) {
            (Some(w), Some(ema), Some(scale))
                if current_idx >= w
                    && close.is_finite()
                    && ema.is_finite()
                    && scale.is_finite()
                    && scale > 0.0
                    && close < ema =>
            {
                base_short_th * scale
            }
            _ => base_short_th,
        }
    }

    fn bear_short_size_multiplier(
        &self,
        dir: SignalDirection,
        close: f64,
        current_idx: usize,
        macro_ema: Option<f64>,
    ) -> f64 {
        if dir != SignalDirection::Short {
            return 1.0;
        }
        match (
            self.hedge_config.macro_ema_window,
            macro_ema,
            self.hedge_config.bear_short_size_mult,
        ) {
            (Some(w), Some(ema), Some(mult))
                if current_idx >= w
                    && close.is_finite()
                    && ema.is_finite()
                    && mult.is_finite()
                    && mult > 0.0
                    && close < ema =>
            {
                mult
            }
            _ => 1.0,
        }
    }

    fn mr_macro_entry_allowed(
        &self,
        close: f64,
        current_idx: usize,
        macro_ema: Option<f64>,
    ) -> (bool, bool) {
        if !self.hedge_config.mr_align_macro {
            return (true, true);
        }
        let (Some(w), Some(ema)) = (self.hedge_config.macro_ema_window, macro_ema) else {
            return (true, true);
        };
        if current_idx < w || !close.is_finite() || !ema.is_finite() {
            return (true, true);
        }
        if close >= ema {
            (true, false)
        } else {
            (false, true)
        }
    }

    fn extract_features_for_tf(
        tf: Option<Timeframe>,
        history: &[Kline],
        current_idx: usize,
    ) -> Option<Vec<f64>> {
        match tf {
            Some(Timeframe::D1) => D1FeatureMatrix::extract_single_vector(history, current_idx),
            Some(Timeframe::H4) => H4FeatureMatrix::extract_single_vector(history, current_idx),
            Some(Timeframe::H1) => H1FeatureMatrix::extract_single_vector(history, current_idx),
            Some(Timeframe::M15) => M15FeatureMatrix::extract_single_vector(history, current_idx),
            _ => FeatureMatrix::extract_single_vector(history, current_idx),
        }
    }

    fn predict_at(&self, history: &[Kline], current_idx: usize) -> Option<f64> {
        if let Some(ref preds) = self.cached_predictions {
            if current_idx < preds.len() {
                return Some(preds[current_idx]);
            }
        }
        let p_feats = Self::extract_features_for_tf(self.timeframe, history, current_idx)?;
        let p_pred = self.model.predict_single(&p_feats).unwrap_or(0.0);
        if let Some(ref sec) = self.secondary_model {
            let s_tf = sec.timeframe().or(self.timeframe);
            let s_pred = if s_tf == self.timeframe {
                sec.predict_single(&p_feats).unwrap_or(0.0)
            } else {
                let s_feats = Self::extract_features_for_tf(s_tf, history, current_idx)?;
                sec.predict_single(&s_feats).unwrap_or(0.0)
            };
            let w = self.primary_weight;
            Some(w * p_pred + (1.0 - w) * s_pred)
        } else {
            Some(p_pred)
        }
    }

    fn primary_size_multiplier(&self, close: f64, atr: Option<f64>) -> f64 {
        compute_vol_target_multiplier_bounded(
            close,
            atr,
            self.hedge_config.vol_target_pct,
            self.hedge_config.vol_min_mult,
            self.hedge_config.vol_max_mult,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn update_mr_active(
        was_active: bool,
        history: &[Kline],
        current_idx: usize,
        bb_z: Option<f64>,
        rsi: Option<f64>,
        open: f64,
        close: f64,
        is_long: bool,
        entry_z: f64,
        exit_z: f64,
        rsi_thresh: f64,
        require_rejection: bool,
        mr_max_ker: Option<f64>,
        ker_window: usize,
    ) -> bool {
        match bb_z {
            Some(z) if was_active => {
                if is_long {
                    z < exit_z
                } else {
                    z > -exit_z
                }
            }
            Some(z) => {
                let ker_ok = mr_max_ker.map_or(true, |max_k| {
                    TreeBoostMrIndicators::kaufman_er(history, current_idx, ker_window)
                        .is_some_and(|k| k <= max_k)
                });
                if !ker_ok {
                    return false;
                }
                rsi.map_or(false, |r| {
                    let rejection_ok = if require_rejection {
                        if is_long {
                            close > open
                        } else {
                            close < open
                        }
                    } else {
                        true
                    };
                    if is_long {
                        z <= -entry_z && r <= rsi_thresh && rejection_ok
                    } else {
                        z >= entry_z && r >= rsi_thresh && rejection_ok
                    }
                })
            }
            None => false,
        }
    }

    fn mr_leg(
        &self,
        is_long: bool,
        close: f64,
        atr: Option<f64>,
        bb_z: Option<f64>,
        entry_z: f64,
    ) -> HedgeLegAction {
        if !close.is_finite() || close <= 0.0 || self.hedge_config.hedge_size_mult <= 0.0 {
            return HedgeLegAction::Close;
        }
        let raw_sl = if self.hedge_config.hedge_sl_atr_mult > 0.0 {
            atr.map(|a| {
                if is_long {
                    close - self.hedge_config.hedge_sl_atr_mult * a
                } else {
                    close + self.hedge_config.hedge_sl_atr_mult * a
                }
            })
            .filter(|&p| p.is_finite() && p > 0.0)
        } else {
            None
        };
        let sl = match (
            raw_sl,
            self.hedge_config
                .max_sl_pct
                .filter(|&p| p.is_finite() && p > 0.0),
        ) {
            (Some(sl_price), Some(pct)) => {
                let max_dist = close * pct;
                let clamped = if is_long {
                    let atr_sl = (close - sl_price).max(0.0);
                    close - atr_sl.min(max_dist)
                } else {
                    let atr_sl = (sl_price - close).max(0.0);
                    close + atr_sl.min(max_dist)
                };
                if clamped.is_finite() && clamped > 0.0 {
                    Some(clamped)
                } else {
                    Some(sl_price)
                }
            }
            (other, _) => other,
        };
        let tp = if self.hedge_config.hedge_tp_atr_mult > 0.0 {
            atr.map(|a| {
                if is_long {
                    close + self.hedge_config.hedge_tp_atr_mult * a
                } else {
                    close - self.hedge_config.hedge_tp_atr_mult * a
                }
            })
            .filter(|&p| p.is_finite() && p > 0.0)
        } else {
            None
        };
        let h_strength = bb_z
            .map(|zv| (zv.abs() / (entry_z * 2.0)).clamp(0.25, 1.0))
            .unwrap_or(0.5);
        let mr_size_mult = self.hedge_config.hedge_size_mult
            * compute_vol_target_multiplier_bounded(
                close,
                atr,
                self.hedge_config.mr_vol_target_pct,
                self.hedge_config.vol_min_mult,
                self.hedge_config.vol_max_mult,
            );
        if !mr_size_mult.is_finite() || mr_size_mult <= 0.0 {
            return HedgeLegAction::Close;
        }
        HedgeLegAction::open_or_keep_with_regime(
            h_strength,
            sl,
            tp,
            mr_size_mult,
            TradeRegime::MeanReversionHedge,
        )
    }
}

impl Strategy for TreeBoostStrategy {
    fn name(&self) -> &str {
        &self.name
    }

    fn clear_cache(&mut self) {
        TreeBoostStrategy::clear_cache(self);
    }

    fn on_warmup_end(&mut self) {
        TreeBoostStrategy::on_warmup_end(self);
    }

    fn sync_open_legs(&mut self, long_open: bool, short_open: bool) {
        let mut invalidated = false;
        match self.decision.current_direction() {
            SignalDirection::Long if !long_open => {
                self.decision.reset();
                self.primary_cooldown_left = self.hedge_config.primary_cooldown_bars;
                invalidated = true;
            }
            SignalDirection::Short if !short_open => {
                self.decision.reset();
                self.primary_cooldown_left = self.hedge_config.primary_cooldown_bars;
                invalidated = true;
            }
            _ => {}
        }
        if !long_open && self.hedge_long_active {
            self.hedge_long_active = false;
            self.mr_cooldown_left = self.hedge_config.mr_cooldown_bars;
            invalidated = true;
        }
        if !short_open && self.hedge_short_active {
            self.hedge_short_active = false;
            self.mr_cooldown_left = self.hedge_config.mr_cooldown_bars;
            invalidated = true;
        }
        if invalidated {
            self.last_eval_idx = None;
            self.last_eval_signal = None;
            self.last_hedge_idx = None;
            self.last_hedge_signal = None;
        }
    }

    fn evaluate(&mut self, history: &[Kline], current_idx: usize) -> Signal {
        if current_idx >= history.len() {
            return Signal::flat(0);
        }
        if self.last_eval_idx.map_or(false, |prev| current_idx < prev) {
            self.reset_runtime_state();
        }
        if self.last_eval_idx == Some(current_idx) {
            if let Some(ref sig) = self.last_eval_signal {
                return sig.clone();
            }
        }

        let is_new_bar = self.last_eval_idx != Some(current_idx);
        let cooldown_blocked = if is_new_bar && self.primary_cooldown_left > 0 {
            self.primary_cooldown_left -= 1;
            self.decision.current_direction() == SignalDirection::Flat
        } else {
            self.primary_cooldown_left > 0
                && self.decision.current_direction() == SignalDirection::Flat
        };

        let ts = history[current_idx].timestamp;
        let macro_ema = self.update_macro_ema(history, current_idx);
        let warmup_bars = self.warmup_bars();
        let ker_window = self.hedge_config.ker_window.unwrap_or(20);
        let atr_window = self.hedge_config.atr_window.unwrap_or(14);

        let sig = if !self.model.is_trained()
            || self.secondary_model.as_ref().is_some_and(|s| !s.is_trained())
            || current_idx < warmup_bars
        {
            self.decision.reset();
            Signal::flat(ts)
        } else if cooldown_blocked {
            Signal::flat(ts)
        } else {
            let prev_dir = self.decision.current_direction();
            let ker_blocked = self.hedge_config.primary_min_ker.is_some_and(|min_k| {
                TreeBoostMrIndicators::kaufman_er(history, current_idx, ker_window)
                    .is_some_and(|k| k < min_k)
            });
            if prev_dir == SignalDirection::Flat && ker_blocked {
                Signal::flat(ts)
            } else {
                match self.predict_at(history, current_idx) {
                    Some(predicted_return) => {
                        let long_th = self.effective_long_threshold(
                            self.model.config().long_threshold,
                            history[current_idx].close,
                            current_idx,
                            macro_ema,
                        );
                        let short_th = self.effective_short_threshold(
                            self.model.config().short_threshold,
                            history[current_idx].close,
                            current_idx,
                            macro_ema,
                        );
                        let step_sig = self.decision.step_with_profit_lock_with_atr(
                            history,
                            current_idx,
                            predicted_return,
                            long_th,
                            short_th,
                            self.hedge_config.primary_sl_atr_mult,
                            self.hedge_config.primary_tp_atr_mult,
                            self.hedge_config.trailing_atr_mult,
                            self.hedge_config.min_hold_bars,
                            self.hedge_config.hysteresis_frac,
                            self.hedge_config.trail_activate_atr_mult,
                            atr_window,
                        );
                        let is_new_entry = step_sig.direction != SignalDirection::Flat
                            && step_sig.direction != prev_dir;
                        let blocked_counter_macro = is_new_entry
                            && self.is_counter_macro(
                                step_sig.direction,
                                history[current_idx].close,
                                current_idx,
                                macro_ema,
                            )
                            && self
                                .hedge_config
                                .counter_macro_size_mult
                                .is_some_and(|m| m <= 0.0);
                        if (is_new_entry && ker_blocked) || blocked_counter_macro {
                            self.decision.reset();
                            Signal::flat(ts)
                        } else {
                            clamp_signal_max_sl(
                                step_sig,
                                history[current_idx].close,
                                self.hedge_config.max_sl_pct,
                            )
                        }
                    }
                    None => {
                        self.decision.reset();
                        Signal::flat(ts)
                    }
                }
            }
        };

        self.last_eval_idx = Some(current_idx);
        self.last_eval_signal = Some(sig.clone());
        sig
    }

    fn evaluate_hedge(&mut self, history: &[Kline], current_idx: usize) -> HedgeSignal {
        let atr_window = self.hedge_config.atr_window.unwrap_or(14);
        if !self.hedge_config.enabled {
            let primary = self.evaluate(history, current_idx);
            let mut hedge_sig = build_vol_scaled_primary_hedge_signal_with_atr(
                primary.clone(),
                history,
                current_idx,
                self.hedge_config.vol_target_pct,
                self.hedge_config.vol_min_mult,
                self.hedge_config.vol_max_mult,
                atr_window,
            );
            if current_idx < history.len() {
                let need_macro = self
                    .hedge_config
                    .counter_macro_size_mult
                    .is_some_and(|m| m > 0.0)
                    || self
                        .hedge_config
                        .bear_short_size_mult
                        .is_some_and(|m| m > 0.0);
                if need_macro {
                    let macro_ema = self.update_macro_ema(history, current_idx);
                    let close = history[current_idx].close;
                    if let Some(mult) = self
                        .hedge_config
                        .counter_macro_size_mult
                        .filter(|&m| m > 0.0)
                    {
                        if self.is_counter_macro(primary.direction, close, current_idx, macro_ema) {
                            match primary.direction {
                                SignalDirection::Long => {
                                    if let HedgeLegAction::OpenOrKeep {
                                        ref mut size_multiplier,
                                        ..
                                    } = hedge_sig.long
                                    {
                                        *size_multiplier *= mult;
                                    }
                                }
                                SignalDirection::Short => {
                                    if let HedgeLegAction::OpenOrKeep {
                                        ref mut size_multiplier,
                                        ..
                                    } = hedge_sig.short
                                    {
                                        *size_multiplier *= mult;
                                    }
                                }
                                SignalDirection::Flat => {}
                            }
                        }
                    }
                    let bear_mult = self.bear_short_size_multiplier(
                        primary.direction,
                        close,
                        current_idx,
                        macro_ema,
                    );
                    if (bear_mult - 1.0).abs() > 1e-12 {
                        if let HedgeLegAction::OpenOrKeep {
                            ref mut size_multiplier,
                            ..
                        } = hedge_sig.short
                        {
                            *size_multiplier *= bear_mult;
                        }
                    }
                }
                self.last_hedge_idx = Some(current_idx);
                self.last_hedge_signal = Some(hedge_sig);
            }
            return hedge_sig;
        }
        if current_idx >= history.len() {
            return HedgeSignal::flat(0);
        }
        if self.last_hedge_idx.map_or(false, |prev| current_idx < prev) {
            self.reset_runtime_state();
        }
        if self.last_hedge_idx == Some(current_idx) {
            return self
                .last_hedge_signal
                .unwrap_or_else(|| HedgeSignal::hold(history[current_idx].timestamp));
        }

        let warmup_bars = self.warmup_bars();
        let ts = history[current_idx].timestamp;
        let primary = self.evaluate(history, current_idx);
        let macro_ema = self.update_macro_ema(history, current_idx);
        if current_idx < warmup_bars {
            self.hedge_long_active = false;
            self.hedge_short_active = false;
            let flat = HedgeSignal::flat(ts);
            self.last_hedge_idx = Some(current_idx);
            self.last_hedge_signal = Some(flat);
            return flat;
        }

        let mr_cooldown_blocked = if self.mr_cooldown_left > 0 {
            self.mr_cooldown_left -= 1;
            true
        } else {
            false
        };

        let open = history[current_idx].open;
        let close = history[current_idx].close;
        let bb_window = self.hedge_config.bb_window.unwrap_or(20);
        let rsi_window = self.hedge_config.rsi_window.unwrap_or(14);
        let ker_window = self.hedge_config.ker_window.unwrap_or(20);
        let atr = TreeBoostSignalDecision::causal_atr(history, current_idx, atr_window);
        let mut primary_mult = self.primary_size_multiplier(close, atr);
        if let Some(mult) = self
            .hedge_config
            .counter_macro_size_mult
            .filter(|&m| m > 0.0)
        {
            if self.is_counter_macro(primary.direction, close, current_idx, macro_ema) {
                primary_mult *= mult;
            }
        }
        primary_mult *= self.bear_short_size_multiplier(
            primary.direction,
            close,
            current_idx,
            macro_ema,
        );
        let (allow_macro_long, allow_macro_short) =
            self.mr_macro_entry_allowed(close, current_idx, macro_ema);
        let allow_mr_long_entry = !mr_cooldown_blocked && allow_macro_long;
        let allow_mr_short_entry = !mr_cooldown_blocked && allow_macro_short;
        let bb_z = TreeBoostMrIndicators::bb_zscore(history, current_idx, bb_window);
        let rsi = TreeBoostMrIndicators::rsi(history, current_idx, rsi_window);
        let entry_z = self.hedge_config.hedge_entry_z.max(1e-6);
        let exit_z = self.hedge_config.mr_exit_z;
        let max_ker = self.hedge_config.mr_max_ker;
        let block_against_primary = self.hedge_config.mr_block_against_primary;
        let req_rej = self.hedge_config.mr_require_rejection;

        let hedge_sig = match primary.direction {
            SignalDirection::Long => {
                self.hedge_short_active = if block_against_primary
                    || (!self.hedge_short_active && !allow_mr_short_entry)
                {
                    false
                } else {
                    Self::update_mr_active(
                        self.hedge_short_active,
                        history,
                        current_idx,
                        bb_z,
                        rsi,
                        open,
                        close,
                        false,
                        entry_z,
                        exit_z,
                        self.hedge_config.mr_rsi_high,
                        req_rej,
                        max_ker,
                        ker_window,
                    )
                };
                let long = HedgeLegAction::open_or_keep(
                    primary.strength,
                    primary.stop_loss_price,
                    primary.take_profit_price,
                    primary_mult,
                );
                let short = if self.hedge_short_active {
                    let act = self.mr_leg(false, close, atr, bb_z, entry_z);
                    if !matches!(act, HedgeLegAction::OpenOrKeep { .. }) {
                        self.hedge_short_active = false;
                    }
                    act
                } else {
                    HedgeLegAction::Close
                };
                HedgeSignal {
                    timestamp: ts,
                    long,
                    short,
                }
            }
            SignalDirection::Short => {
                self.hedge_long_active = if block_against_primary
                    || (!self.hedge_long_active && !allow_mr_long_entry)
                {
                    false
                } else {
                    Self::update_mr_active(
                        self.hedge_long_active,
                        history,
                        current_idx,
                        bb_z,
                        rsi,
                        open,
                        close,
                        true,
                        entry_z,
                        exit_z,
                        self.hedge_config.mr_rsi_low,
                        req_rej,
                        max_ker,
                        ker_window,
                    )
                };
                let short = HedgeLegAction::open_or_keep(
                    primary.strength,
                    primary.stop_loss_price,
                    primary.take_profit_price,
                    primary_mult,
                );
                let long = if self.hedge_long_active {
                    let act = self.mr_leg(true, close, atr, bb_z, entry_z);
                    if !matches!(act, HedgeLegAction::OpenOrKeep { .. }) {
                        self.hedge_long_active = false;
                    }
                    act
                } else {
                    HedgeLegAction::Close
                };
                HedgeSignal {
                    timestamp: ts,
                    long,
                    short,
                }
            }
            SignalDirection::Flat => {
                self.hedge_long_active = if !self.hedge_long_active && !allow_mr_long_entry {
                    false
                } else {
                    Self::update_mr_active(
                        self.hedge_long_active,
                        history,
                        current_idx,
                        bb_z,
                        rsi,
                        open,
                        close,
                        true,
                        entry_z,
                        exit_z,
                        self.hedge_config.mr_rsi_low,
                        req_rej,
                        max_ker,
                        ker_window,
                    )
                };
                self.hedge_short_active = if !self.hedge_short_active && !allow_mr_short_entry {
                    false
                } else {
                    Self::update_mr_active(
                        self.hedge_short_active,
                        history,
                        current_idx,
                        bb_z,
                        rsi,
                        open,
                        close,
                        false,
                        entry_z,
                        exit_z,
                        self.hedge_config.mr_rsi_high,
                        req_rej,
                        max_ker,
                        ker_window,
                    )
                };
                if self.hedge_long_active && self.hedge_short_active {
                    if bb_z.unwrap_or(0.0) < 0.0 {
                        self.hedge_short_active = false;
                    } else {
                        self.hedge_long_active = false;
                    }
                }
                let long = if self.hedge_long_active {
                    let act = self.mr_leg(true, close, atr, bb_z, entry_z);
                    if !matches!(act, HedgeLegAction::OpenOrKeep { .. }) {
                        self.hedge_long_active = false;
                    }
                    act
                } else {
                    HedgeLegAction::Close
                };
                let short = if self.hedge_short_active {
                    let act = self.mr_leg(false, close, atr, bb_z, entry_z);
                    if !matches!(act, HedgeLegAction::OpenOrKeep { .. }) {
                        self.hedge_short_active = false;
                    }
                    act
                } else {
                    HedgeLegAction::Close
                };
                HedgeSignal {
                    timestamp: ts,
                    long,
                    short,
                }
            }
        };

        self.last_hedge_idx = Some(current_idx);
        self.last_hedge_signal = Some(hedge_sig);
        hedge_sig
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::model_config::ModelConfig;

    fn sample_klines(n: usize) -> Vec<Kline> {
        (0..n)
            .map(|i| {
                let p = 100.0 + (i as f64) * 0.1;
                Kline {
                    timestamp: (i as i64 + 1) * 3600,
                    open: p,
                    high: p + 0.5,
                    low: p - 0.5,
                    close: p,
                    volume: 100.0,
                }
            })
            .collect()
    }

    fn sample_trained_model() -> TreeBoostModel {
        let mut model = TreeBoostModel::new(ModelConfig::default());
        let n = 20;
        let f_dim = crate::features::FeatureMatrix::num_features();
        let x: Vec<f64> = (0..n * f_dim).map(|i| (i as f64) * 0.01).collect();
        let y: Vec<f64> = (0..n).map(|i| if i % 2 == 0 { 0.01 } else { -0.01 }).collect();
        model.train_from_matrix(&x, &y, f_dim).unwrap();
        model
    }

    #[test]
    fn test_treeboost_strategy_warmup_and_untrained() {
        let model = TreeBoostModel::new(ModelConfig::default());
        let mut strat = TreeBoostStrategy::new(model);
        let klines = sample_klines(40);
        let sig = strat.evaluate(&klines, 10);
        assert_eq!(sig.direction, SignalDirection::Flat);
        assert_eq!(strat.last_direction(), SignalDirection::Flat);
    }

    #[test]
    fn test_treeboost_strategy_long_hysteresis() {
        let model = sample_trained_model();
        let mut strat = TreeBoostStrategy::new(model);
        let klines = sample_klines(45);
        let mut preds = vec![0.0; 45];
        preds[36] = 0.005;
        preds[37] = 0.001;
        preds[38] = 0.001;
        preds[39] = -0.0001;
        preds[40] = 0.001;
        strat.set_cached_predictions(preds);

        let sig36 = strat.evaluate(&klines, 36);
        assert_eq!(sig36.direction, SignalDirection::Long);
        assert!(sig36.stop_loss_price.is_some());
        assert!(sig36.stop_loss_price.unwrap() < klines[36].close);
        assert_eq!(strat.last_direction(), SignalDirection::Long);

        let sig37 = strat.evaluate(&klines, 37);
        assert_eq!(sig37.direction, SignalDirection::Long);
        let expected_strength = (0.001 / 0.002f64).clamp(0.25, 1.0);
        assert!((sig37.strength - expected_strength).abs() < 1e-6);
        assert_eq!(strat.last_direction(), SignalDirection::Long);

        let sig38 = strat.evaluate(&klines, 38);
        assert_eq!(sig38.direction, SignalDirection::Long);
        assert_eq!(strat.last_direction(), SignalDirection::Long);

        let sig39 = strat.evaluate(&klines, 39);
        assert_eq!(sig39.direction, SignalDirection::Flat);
        assert_eq!(strat.last_direction(), SignalDirection::Flat);

        let sig40 = strat.evaluate(&klines, 40);
        assert_eq!(sig40.direction, SignalDirection::Flat);
        assert_eq!(strat.last_direction(), SignalDirection::Flat);
    }

    #[test]
    fn test_treeboost_strategy_short_hysteresis() {
        let model = sample_trained_model();
        let mut strat = TreeBoostStrategy::new(model);
        let klines = sample_klines(45);
        let mut preds = vec![0.0; 45];
        preds[36] = -0.005;
        preds[37] = -0.001;
        preds[38] = -0.001;
        preds[39] = 0.0001;
        preds[40] = -0.001;
        strat.set_cached_predictions(preds);

        let sig36 = strat.evaluate(&klines, 36);
        assert_eq!(sig36.direction, SignalDirection::Short);
        assert!(sig36.stop_loss_price.is_some());
        assert!(sig36.stop_loss_price.unwrap() > klines[36].close);
        assert_eq!(strat.last_direction(), SignalDirection::Short);

        let sig37 = strat.evaluate(&klines, 37);
        assert_eq!(sig37.direction, SignalDirection::Short);
        let expected_strength = (0.001 / 0.002f64).clamp(0.25, 1.0);
        assert!((sig37.strength - expected_strength).abs() < 1e-6);
        assert_eq!(strat.last_direction(), SignalDirection::Short);

        let sig38 = strat.evaluate(&klines, 38);
        assert_eq!(sig38.direction, SignalDirection::Short);
        assert_eq!(strat.last_direction(), SignalDirection::Short);

        let sig39 = strat.evaluate(&klines, 39);
        assert_eq!(sig39.direction, SignalDirection::Flat);
        assert_eq!(strat.last_direction(), SignalDirection::Flat);

        let sig40 = strat.evaluate(&klines, 40);
        assert_eq!(sig40.direction, SignalDirection::Flat);
        assert_eq!(strat.last_direction(), SignalDirection::Flat);
    }

    #[test]
    fn test_treeboost_strategy_cache_reset_clears_direction() {
        let model = sample_trained_model();
        let mut strat = TreeBoostStrategy::new(model);
        let klines = sample_klines(45);
        let mut preds = vec![0.0; 45];
        preds[36] = 0.005;
        strat.set_cached_predictions(preds.clone());

        let sig36 = strat.evaluate(&klines, 36);
        assert_eq!(sig36.direction, SignalDirection::Long);
        assert_eq!(strat.last_direction(), SignalDirection::Long);

        strat.clear_cache();
        assert_eq!(strat.last_direction(), SignalDirection::Flat);

        preds[37] = 0.001;
        strat.set_cached_predictions(preds);
        assert_eq!(strat.last_direction(), SignalDirection::Flat);

        let sig37 = strat.evaluate(&klines, 37);
        assert_eq!(sig37.direction, SignalDirection::Flat);
        assert_eq!(strat.last_direction(), SignalDirection::Flat);
    }

    #[test]
    fn test_treeboost_strategy_min_hold_bars_and_strength_floor() {
        let model = sample_trained_model();
        let mut strat = TreeBoostStrategy::new(model).with_timeframe(Some(Timeframe::H1));
        assert_eq!(strat.hedge_config().min_hold_bars, 12);

        let start = H1FeatureMatrix::WARMUP_BARS + 1;
        let n = start + 18;
        let klines = sample_klines(n);
        let mut preds = vec![0.0; n];
        preds[start] = 0.0021;
        for idx in (start + 1)..=(start + 12) {
            preds[idx] = -0.005;
        }
        strat.set_cached_predictions(preds);

        let sig0 = strat.evaluate(&klines, start);
        assert_eq!(sig0.direction, SignalDirection::Long);
        assert!((sig0.strength - 0.35).abs() < 1e-6);

        for idx in (start + 1)..=(start + 11) {
            let sig = strat.evaluate(&klines, idx);
            assert_eq!(sig.direction, SignalDirection::Long);
            assert!((sig.strength - 0.25).abs() < 1e-6);
        }

        let sig_flip = strat.evaluate(&klines, start + 12);
        assert_eq!(sig_flip.direction, SignalDirection::Short);
    }

    #[test]
    fn test_treeboost_evaluate_hedge_disabled_delegates_to_net_signal() {
        let model = sample_trained_model();
        let mut strat = TreeBoostStrategy::new(model).with_hedge_enabled(false);
        let klines = sample_klines(45);
        let mut preds = vec![0.0; 45];
        preds[36] = 0.005;
        strat.set_cached_predictions(preds);

        let h_sig = strat.evaluate_hedge(&klines, 36);
        assert!(matches!(h_sig.long, HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 1.0).abs() < 1e-9));
        assert_eq!(h_sig.short, HedgeLegAction::Close);
    }

    #[test]
    fn test_treeboost_evaluate_hedge_secondary_counter_trend_lifecycle() {
        let model = sample_trained_model();
        let mut strat = TreeBoostStrategy::new(model)
            .with_timeframe(None)
            .with_hedge_enabled(true);
        let mut klines = sample_klines(45);
        for i in 1..36 {
            let prev = klines[i - 1].close;
            let delta = if i % 2 == 0 { 0.002 } else { -0.001 };
            klines[i].close = prev * (1.0 + delta);
            klines[i].open = prev;
            klines[i].high = klines[i].close.max(prev) + 0.3;
            klines[i].low = klines[i].close.min(prev) - 0.3;
        }
        klines[36].close = klines[35].close * 1.001;
        klines[37].close = klines[36].close * 1.12;
        klines[37].open = klines[37].close + 0.3;
        klines[37].high = klines[37].open + 0.5;
        klines[38].close = klines[37].close * 0.99;
        klines[39].close = klines[35].close * 0.96;
        klines[39].low = klines[39].close - 0.5;
        klines[40].close = klines[39].close * 0.999;
        klines[40].open = klines[39].close;
        klines[40].high = klines[40].open + 0.3;
        klines[40].low = klines[40].close - 0.3;

        let mut preds = vec![0.0; 45];
        preds[36] = 0.005;
        preds[37] = 0.003;
        preds[38] = 0.003;
        preds[39] = 0.003;
        preds[40] = -0.005;
        strat.set_cached_predictions(preds);

        let s36 = strat.evaluate_hedge(&klines, 36);
        assert!(matches!(s36.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(s36.short, HedgeLegAction::Close);

        let s37 = strat.evaluate_hedge(&klines, 37);
        assert!(matches!(s37.long, HedgeLegAction::OpenOrKeep { .. }));
        assert!(matches!(
            s37.short,
            HedgeLegAction::OpenOrKeep {
                stop_loss_price: Some(_),
                take_profit_price: Some(_),
                size_multiplier,
                ..
            } if (size_multiplier - 0.40).abs() < 1e-9
        ));

        let s38 = strat.evaluate_hedge(&klines, 38);
        assert!(matches!(s38.short, HedgeLegAction::OpenOrKeep { .. }));

        let s39 = strat.evaluate_hedge(&klines, 39);
        assert!(matches!(s39.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(s39.short, HedgeLegAction::Close);

        let s40 = strat.evaluate_hedge(&klines, 40);
        assert_eq!(s40.long, HedgeLegAction::Close);
        assert!(matches!(s40.short, HedgeLegAction::OpenOrKeep { .. }));
    }

    #[test]
    fn test_treeboost_evaluate_hedge_flat_primary_allows_mr_legs() {
        let model = sample_trained_model();
        let mut strat = TreeBoostStrategy::new(model)
            .with_timeframe(None)
            .with_hedge_enabled(true);
        let mut klines = sample_klines(45);
        for i in 1..36 {
            let prev = klines[i - 1].close;
            let delta = if i % 2 == 0 { 0.002 } else { -0.001 };
            klines[i].close = prev * (1.0 + delta);
            klines[i].open = prev;
            klines[i].high = klines[i].close.max(prev) + 0.3;
            klines[i].low = klines[i].close.min(prev) - 0.3;
        }
        klines[36].close = klines[35].close;
        klines[37].close = klines[36].close * 0.88;
        klines[37].open = klines[37].close - 0.3;
        klines[37].low = klines[37].open - 0.5;
        klines[38].close = klines[37].close * 1.01;
        klines[39].close = klines[35].close * 1.02;

        strat.set_cached_predictions(vec![0.0; 45]);

        let s37 = strat.evaluate_hedge(&klines, 37);
        assert!(matches!(
            s37.long,
            HedgeLegAction::OpenOrKeep {
                stop_loss_price: Some(_),
                take_profit_price: Some(_),
                size_multiplier,
                ..
            } if (size_multiplier - 0.40).abs() < 1e-9
        ));
        assert_eq!(s37.short, HedgeLegAction::Close);

        let s38 = strat.evaluate_hedge(&klines, 38);
        assert!(matches!(s38.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(s38.short, HedgeLegAction::Close);

        let s39 = strat.evaluate_hedge(&klines, 39);
        assert_eq!(s39.long, HedgeLegAction::Close);
        assert_eq!(s39.short, HedgeLegAction::Close);
    }

    #[test]
    fn test_treeboost_evaluate_hedge_requires_rejection_candle() {
        let model = sample_trained_model();
        let mut strat = TreeBoostStrategy::new(model)
            .with_timeframe(Some(Timeframe::H4))
            .with_hedge_enabled(true);
        let mut klines = sample_klines(45);
        for i in 1..36 {
            let prev = klines[i - 1].close;
            let delta = if i % 2 == 0 { 0.002 } else { -0.001 };
            klines[i].close = prev * (1.0 + delta);
            klines[i].open = prev;
            klines[i].high = klines[i].close.max(prev) + 0.3;
            klines[i].low = klines[i].close.min(prev) - 0.3;
        }
        klines[36].close = klines[35].close;
        klines[37].open = klines[36].close;
        klines[37].close = klines[36].close * 0.85;
        klines[37].low = klines[37].close - 0.5;

        strat.set_cached_predictions(vec![0.0; 45]);
        let s37 = strat.evaluate_hedge(&klines, 37);
        assert_eq!(s37.long, HedgeLegAction::Close);
        assert_eq!(s37.short, HedgeLegAction::Close);
    }

    #[test]
    fn test_treeboost_strategy_max_sl_pct_clamps_primary_sl() {
        let model = sample_trained_model();
        let mut klines = sample_klines(45);
        for k in &mut klines {
            k.high = k.close + 5.0;
            k.low = k.close - 5.0;
        }
        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::H4), false);
        cfg.primary_sl_atr_mult = 2.2;
        cfg.max_sl_pct = Some(0.028);

        let mut strat_clamped = TreeBoostStrategy::new(model).with_hedge_config(cfg);
        let mut preds = vec![0.0; 45];
        preds[36] = 0.005;
        preds[42] = -0.005;
        strat_clamped.set_cached_predictions(preds.clone());

        let sig_long = strat_clamped.evaluate(&klines, 36);
        assert_eq!(sig_long.direction, SignalDirection::Long);
        let c36 = klines[36].close;
        assert!((sig_long.stop_loss_price.unwrap() - c36 * (1.0 - 0.028)).abs() < 1e-6);

        let mut cfg_unclamped = cfg;
        cfg_unclamped.max_sl_pct = None;
        let mut strat_raw = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_unclamped);
        strat_raw.set_cached_predictions(preds);
        let sig_raw_long = strat_raw.evaluate(&klines, 36);
        assert!(sig_raw_long.stop_loss_price.unwrap() < sig_long.stop_loss_price.unwrap());

        for idx in 37..=41 {
            strat_clamped.evaluate(&klines, idx);
        }
        let sig_short = strat_clamped.evaluate(&klines, 42);
        assert_eq!(sig_short.direction, SignalDirection::Short);
        let c42 = klines[42].close;
        assert!((sig_short.stop_loss_price.unwrap() - c42 * (1.0 + 0.028)).abs() < 1e-6);
    }

    #[test]
    fn test_sync_open_legs_resets_decision_when_closed_hedge_disabled_and_enabled() {
        for hedge_enabled in [false, true] {
            let mut strat = TreeBoostStrategy::new(sample_trained_model())
                .with_hedge_enabled(hedge_enabled);
            let klines = sample_klines(45);
            let mut preds = vec![0.0; 45];
            preds[36] = 0.005;
            preds[37] = 0.001;
            preds[38] = -0.005;
            preds[39] = -0.001;
            strat.set_cached_predictions(preds);

            let s36 = strat.evaluate(&klines, 36);
            assert_eq!(s36.direction, SignalDirection::Long);
            assert_eq!(strat.decision.current_direction(), SignalDirection::Long);

            strat.sync_open_legs(true, false);
            assert_eq!(strat.decision.current_direction(), SignalDirection::Long);

            strat.sync_open_legs(false, false);
            assert_eq!(strat.decision.current_direction(), SignalDirection::Flat);
            assert_eq!(strat.decision.bars_held(), 0);

            let s37 = strat.evaluate(&klines, 37);
            assert_eq!(s37.direction, SignalDirection::Flat);

            let s38 = strat.evaluate(&klines, 38);
            assert_eq!(s38.direction, SignalDirection::Short);
            assert_eq!(strat.decision.current_direction(), SignalDirection::Short);

            strat.sync_open_legs(false, true);
            assert_eq!(strat.decision.current_direction(), SignalDirection::Short);

            strat.sync_open_legs(false, false);
            assert_eq!(strat.decision.current_direction(), SignalDirection::Flat);

            let s39 = strat.evaluate(&klines, 39);
            assert_eq!(s39.direction, SignalDirection::Flat);
        }
    }

    #[test]
    fn test_sync_open_legs_clears_cached_signals_for_same_bar_reevaluation() {
        let mut strat = TreeBoostStrategy::new(sample_trained_model())
            .with_timeframe(None)
            .with_hedge_enabled(true);
        let klines = sample_klines(45);
        let mut preds = vec![0.0; 45];
        preds[36] = 0.005;
        strat.set_cached_predictions(preds.clone());

        let h36 = strat.evaluate_hedge(&klines, 36);
        assert!(matches!(h36.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(strat.decision.current_direction(), SignalDirection::Long);

        strat.sync_open_legs(false, false);
        assert_eq!(strat.decision.current_direction(), SignalDirection::Flat);
        assert!(strat.last_eval_idx.is_none());
        assert!(strat.last_hedge_idx.is_none());

        let h36_again = strat.evaluate_hedge(&klines, 36);
        assert!(matches!(h36_again.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(strat.decision.bars_held(), 1);
    }

    #[test]
    fn test_treeboost_evaluate_hedge_regime_gates_and_exit_z() {
        let mut klines = sample_klines(45);
        for i in 1..36 {
            let prev = klines[i - 1].close;
            let delta = if i % 2 == 0 { 0.002 } else { -0.001 };
            klines[i].close = prev * (1.0 + delta);
            klines[i].open = prev;
            klines[i].high = klines[i].close.max(prev) + 0.3;
            klines[i].low = klines[i].close.min(prev) - 0.3;
        }
        klines[36].close = klines[35].close * 1.001;
        klines[37].close = klines[36].close * 1.12;
        klines[37].open = klines[37].close + 0.3;
        klines[37].high = klines[37].open + 0.5;

        let mut cfg_block = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), true);
        cfg_block.mr_block_against_primary = true;
        let mut strat_block = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_block);
        let mut preds = vec![0.0; 45];
        preds[36] = 0.005;
        preds[37] = 0.003;
        strat_block.set_cached_predictions(preds);
        let _ = strat_block.evaluate_hedge(&klines, 36);
        let s37_blocked = strat_block.evaluate_hedge(&klines, 37);
        assert!(matches!(s37_blocked.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(s37_blocked.short, HedgeLegAction::Close);

        let mut cfg_ker = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), true);
        cfg_ker.mr_max_ker = Some(0.10);
        let mut strat_ker = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_ker);
        strat_ker.set_cached_predictions(vec![0.0; 45]);
        let s37_ker_blocked = strat_ker.evaluate_hedge(&klines, 37);
        assert_eq!(s37_ker_blocked.short, HedgeLegAction::Close);

        let active_long = TreeBoostStrategy::update_mr_active(
            true,
            &klines,
            37,
            Some(0.25),
            Some(50.0),
            100.0,
            101.0,
            true,
            1.85,
            0.5,
            30.0,
            true,
            None,
            20,
        );
        assert!(active_long);
        let exited_long = TreeBoostStrategy::update_mr_active(
            true,
            &klines,
            37,
            Some(0.50),
            Some(50.0),
            100.0,
            101.0,
            true,
            1.85,
            0.5,
            30.0,
            true,
            None,
            20,
        );
        assert!(!exited_long);
    }

    #[test]
    fn test_primary_cooldown_blocks_reentry_for_exact_bars_and_respects_cache() {
        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), false);
        cfg.primary_cooldown_bars = 2;
        let mut strat = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        let klines = sample_klines(45);
        let mut preds = vec![0.0; 45];
        preds[36] = 0.005;
        preds[37] = 0.005;
        preds[38] = 0.005;
        preds[39] = 0.005;
        strat.set_cached_predictions(preds);

        assert_eq!(strat.evaluate(&klines, 36).direction, SignalDirection::Long);
        strat.sync_open_legs(false, false);
        assert_eq!(strat.primary_cooldown_left, 2);

        assert_eq!(strat.evaluate(&klines, 37).direction, SignalDirection::Flat);
        assert_eq!(strat.primary_cooldown_left, 1);
        assert_eq!(strat.evaluate(&klines, 37).direction, SignalDirection::Flat);
        assert_eq!(strat.primary_cooldown_left, 1);

        assert_eq!(strat.evaluate(&klines, 38).direction, SignalDirection::Flat);
        assert_eq!(strat.primary_cooldown_left, 0);

        assert_eq!(strat.evaluate(&klines, 39).direction, SignalDirection::Long);
        assert_eq!(strat.primary_cooldown_left, 0);
    }

    #[test]
    fn test_primary_min_ker_suppresses_chop_entry_without_blocking_active_exit() {
        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), false);
        cfg.primary_min_ker = Some(0.30);
        cfg.min_hold_bars = 1;
        let mut strat = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);

        let mut klines = sample_klines(45);
        for i in 16..=37 {
            let c = if i % 2 == 0 { 100.0 } else { 105.0 };
            klines[i].open = c;
            klines[i].close = c;
            klines[i].high = c + 0.5;
            klines[i].low = c - 0.5;
        }
        let mut preds = vec![0.0; 45];
        preds[36] = 0.005;
        strat.set_cached_predictions(preds);

        let ker36 = TreeBoostMrIndicators::kaufman_er(&klines, 36, 20).unwrap();
        assert!(ker36 < 0.30);
        assert_eq!(strat.evaluate(&klines, 36).direction, SignalDirection::Flat);

        let mut trend_klines = sample_klines(45);
        for i in 37..45 {
            let c = if i % 2 == 0 {
                trend_klines[36].close
            } else {
                trend_klines[36].close - 5.0
            };
            trend_klines[i].open = c;
            trend_klines[i].close = c;
            trend_klines[i].high = c + 0.5;
            trend_klines[i].low = c - 0.5;
        }
        let mut preds2 = vec![0.0; 45];
        preds2[36] = 0.005;
        preds2[44] = -0.005;
        for p in preds2.iter_mut().take(44).skip(37) {
            *p = 0.003;
        }
        strat.set_cached_predictions(preds2);
        assert_eq!(strat.evaluate(&trend_klines, 36).direction, SignalDirection::Long);
        assert!(TreeBoostMrIndicators::kaufman_er(&trend_klines, 44, 20).unwrap() < 0.30);
        for idx in 37..=43 {
            assert_eq!(strat.evaluate(&trend_klines, idx).direction, SignalDirection::Long);
        }
        assert_eq!(strat.evaluate(&trend_klines, 44).direction, SignalDirection::Flat);
    }

    #[test]
    fn test_treeboost_evaluate_hedge_mr_vol_target_scales_mr_leg() {
        let mut klines = sample_klines(45);
        for i in 1..36 {
            let prev = klines[i - 1].close;
            let delta = if i % 2 == 0 { 0.002 } else { -0.001 };
            klines[i].close = prev * (1.0 + delta);
            klines[i].open = prev;
            klines[i].high = klines[i].close.max(prev) + 0.3;
            klines[i].low = klines[i].close.min(prev) - 0.3;
        }
        klines[36].close = klines[35].close;
        klines[37].close = klines[36].close * 0.88;
        klines[37].open = klines[37].close - 0.3;
        klines[37].low = klines[37].open - 0.5;

        let mut cfg_none = TreeBoostHedgeConfig::for_timeframe(None, true);
        cfg_none.hedge_size_mult = 2.0;
        cfg_none.mr_vol_target_pct = None;
        let mut strat_none = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_none);
        strat_none.set_cached_predictions(vec![0.0; 45]);

        let s_none = strat_none.evaluate_hedge(&klines, 37);
        assert!(matches!(
            s_none.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 2.0).abs() < 1e-9
        ));

        let mut cfg_vt = cfg_none;
        cfg_vt.mr_vol_target_pct = Some(0.015);
        let mut strat_vt = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_vt);
        strat_vt.set_cached_predictions(vec![0.0; 45]);

        let atr = TreeBoostSignalDecision::causal_atr_14(&klines, 37);
        let expected_mult = 2.0
            * super::super::treeboost_signal_decision::compute_vol_target_multiplier(
                klines[37].close,
                atr,
                Some(0.015),
            );
        let s_vt = strat_vt.evaluate_hedge(&klines, 37);
        assert!(matches!(
            s_vt.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - expected_mult).abs() < 1e-9
        ));

        let mut cfg_custom_bounds = cfg_vt;
        cfg_custom_bounds.vol_target_pct = Some(0.20);
        cfg_custom_bounds.mr_vol_target_pct = Some(0.001);
        cfg_custom_bounds.vol_min_mult = 0.22;
        cfg_custom_bounds.vol_max_mult = 1.60;
        let mut strat_bounds = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_custom_bounds);
        let mut preds_bounds = vec![0.0; 45];
        preds_bounds[37] = 0.005;
        strat_bounds.set_cached_predictions(preds_bounds);
        let s_bounds_primary = strat_bounds.evaluate_hedge(&klines, 37);
        assert!(matches!(
            s_bounds_primary.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 1.60).abs() < 1e-9
        ));
        strat_bounds.set_cached_predictions(vec![0.0; 45]);
        let s_bounds_mr = strat_bounds.evaluate_hedge(&klines, 37);
        assert!(matches!(
            s_bounds_mr.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 2.0 * 0.22).abs() < 1e-9
        ));
    }

    #[test]
    fn test_treeboost_strategy_custom_windows_affect_sl_and_vol_target() {
        let mut klines = sample_klines(120);
        for k in klines.iter_mut().take(120).skip(90) {
            k.high = k.close + 4.0;
            k.low = k.close - 4.0;
        }
        let mut cfg14 = TreeBoostHedgeConfig::for_timeframe(None, true);
        cfg14.vol_target_pct = Some(0.015);
        cfg14.vol_min_mult = 0.1;
        cfg14.vol_max_mult = 5.0;
        let mut cfg56 = cfg14;
        cfg56.atr_window = Some(56);
        cfg56.bb_window = Some(80);
        cfg56.rsi_window = Some(56);
        cfg56.ker_window = Some(80);

        let mut preds = vec![0.0; 120];
        preds[110] = 0.005;

        let mut s14 = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg14);
        s14.set_cached_predictions(preds.clone());
        let h14 = s14.evaluate_hedge(&klines, 110);

        let mut s56 = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg56);
        s56.set_cached_predictions(preds);
        let h56 = s56.evaluate_hedge(&klines, 110);

        match (h14.long, h56.long) {
            (
                HedgeLegAction::OpenOrKeep {
                    stop_loss_price: Some(sl14),
                    size_multiplier: m14,
                    ..
                },
                HedgeLegAction::OpenOrKeep {
                    stop_loss_price: Some(sl56),
                    size_multiplier: m56,
                    ..
                },
            ) => {
                assert!(sl56 > sl14);
                assert!(m56 > m14);
            }
            _ => panic!("expected open long legs"),
        }
    }

    #[test]
    fn test_macro_ema_causal_cache_and_reset() {
        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::H1), true);
        cfg.macro_ema_window = Some(20);
        cfg.counter_macro_size_mult = Some(0.25);
        let mut strat = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);

        let mut klines = sample_klines(80);
        for (i, k) in klines.iter_mut().enumerate() {
            k.close = 100.0 + ((i as f64) * 0.3).sin() * 5.0 + (i as f64) * 0.1;
        }
        let alpha = 2.0 / 21.0;
        let mut expected = vec![klines[0].close; klines.len()];
        for i in 1..klines.len() {
            expected[i] = alpha * klines[i].close + (1.0 - alpha) * expected[i - 1];
        }

        let ema50 = strat.update_macro_ema(&klines, 50).unwrap();
        assert!((ema50 - expected[50]).abs() < 1e-12);
        let ema51 = strat.update_macro_ema(&klines, 51).unwrap();
        assert!((ema51 - expected[51]).abs() < 1e-12);
        let ema51_cached = strat.update_macro_ema(&klines, 51).unwrap();
        assert!((ema51_cached - expected[51]).abs() < 1e-12);

        let mut future_perturbed = klines.clone();
        for k in future_perturbed.iter_mut().skip(52) {
            k.close = 9999.0;
        }
        let mut strat_future = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        let _ = strat_future.update_macro_ema(&future_perturbed, 50).unwrap();
        let ema51_future = strat_future.update_macro_ema(&future_perturbed, 51).unwrap();
        assert!((ema51_future - expected[51]).abs() < 1e-12);

        let ema10_reset = strat.update_macro_ema(&klines, 10).unwrap();
        assert!((ema10_reset - expected[10]).abs() < 1e-12);
        let ema0_reset = strat.update_macro_ema(&klines, 0).unwrap();
        assert!((ema0_reset - expected[0]).abs() < 1e-12);
    }

    #[test]
    fn test_macro_ema_blocks_counter_entry_when_zero_and_scales_when_positive() {
        let n = 90;
        let mut klines = sample_klines(n);
        for (i, k) in klines.iter_mut().enumerate() {
            let p = if i < 60 { 200.0 } else { 150.0 };
            k.open = p;
            k.close = p;
            k.high = p + 0.5;
            k.low = p - 0.5;
        }

        let mut cfg_block = TreeBoostHedgeConfig::for_timeframe(None, true);
        cfg_block.macro_ema_window = Some(40);
        cfg_block.counter_macro_size_mult = Some(0.0);
        cfg_block.vol_target_pct = None;
        cfg_block.min_hold_bars = 3;

        let mut strat_block = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_block);
        let mut preds_block = vec![0.0; n];
        preds_block[65] = 0.005;
        strat_block.set_cached_predictions(preds_block);
        assert_eq!(strat_block.evaluate(&klines, 65).direction, SignalDirection::Flat);
        assert_eq!(strat_block.decision.current_direction(), SignalDirection::Flat);

        let mut klines_open = sample_klines(n);
        for (i, k) in klines_open.iter_mut().enumerate() {
            let p = if i < 65 { 100.0 + (i as f64) * 0.5 } else { 80.0 };
            k.open = p;
            k.close = p;
            k.high = p + 0.5;
            k.low = p - 0.5;
        }
        let mut strat_open = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_block);
        let mut preds_open = vec![0.0; n];
        preds_open[60] = 0.005;
        preds_open[61] = 0.003;
        preds_open[62] = 0.003;
        preds_open[63] = 0.003;
        preds_open[64] = 0.003;
        preds_open[65] = 0.003;
        preds_open[66] = 0.003;
        preds_open[67] = -0.005;
        strat_open.set_cached_predictions(preds_open);
        assert_eq!(strat_open.evaluate(&klines_open, 60).direction, SignalDirection::Long);
        for idx in 61..=66 {
            assert_eq!(strat_open.evaluate(&klines_open, idx).direction, SignalDirection::Long);
        }
        assert_eq!(strat_open.evaluate(&klines_open, 67).direction, SignalDirection::Short);

        let mut cfg_scale = cfg_block;
        cfg_scale.counter_macro_size_mult = Some(0.25);
        let mut strat_scale = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_scale);
        let mut preds_scale = vec![0.0; n];
        preds_scale[65] = 0.005;
        strat_scale.set_cached_predictions(preds_scale.clone());
        let h_scaled = strat_scale.evaluate_hedge(&klines, 65);
        assert!(matches!(
            h_scaled.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 0.25).abs() < 1e-9
        ));

        let mut cfg_scale_disabled = cfg_scale;
        cfg_scale_disabled.enabled = false;
        let mut strat_scale_disabled = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_scale_disabled);
        strat_scale_disabled.set_cached_predictions(preds_scale);
        let h_disabled = strat_scale_disabled.evaluate_hedge(&klines, 65);
        assert!(matches!(
            h_disabled.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 0.25).abs() < 1e-9
        ));
    }

    #[test]
    fn test_bear_short_th_scale_activates_only_in_bear_after_macro_warmup() {
        let n = 80;
        let mut klines = sample_klines(n);
        for (i, k) in klines.iter_mut().enumerate() {
            let p = if i < 50 { 200.0 } else { 150.0 };
            k.open = p;
            k.close = p;
            k.high = p + 0.5;
            k.low = p - 0.5;
        }

        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), false);
        cfg.macro_ema_window = Some(40);
        cfg.bear_short_th_scale = Some(0.45);
        cfg.min_hold_bars = 1;

        let mut preds = vec![0.0; n];
        preds[38] = -0.0012;
        preds[60] = -0.0012;

        let mut strat_bear = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_bear.set_cached_predictions(preds.clone());
        assert_eq!(strat_bear.evaluate(&klines, 38).direction, SignalDirection::Flat);
        assert_eq!(strat_bear.evaluate(&klines, 60).direction, SignalDirection::Short);

        let mut bull_klines = sample_klines(n);
        for k in &mut bull_klines {
            k.open = 200.0;
            k.close = 200.0;
            k.high = 200.5;
            k.low = 199.5;
        }
        let mut strat_bull = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_bull.set_cached_predictions(preds);
        assert_eq!(strat_bull.evaluate(&bull_klines, 60).direction, SignalDirection::Flat);
    }

    #[test]
    fn test_bull_long_th_scale_activates_only_in_bull_after_macro_warmup() {
        let n = 80;
        let mut bull_klines = sample_klines(n);
        for (i, k) in bull_klines.iter_mut().enumerate() {
            let p = if i < 50 { 150.0 } else { 200.0 };
            k.open = p;
            k.close = p;
            k.high = p + 0.5;
            k.low = p - 0.5;
        }

        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), false);
        cfg.macro_ema_window = Some(40);
        cfg.bull_long_th_scale = Some(0.45);
        cfg.min_hold_bars = 1;

        let mut preds = vec![0.0; n];
        preds[38] = 0.0012;
        preds[60] = 0.0012;

        let mut strat_bull = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_bull.set_cached_predictions(preds.clone());
        assert_eq!(strat_bull.evaluate(&bull_klines, 38).direction, SignalDirection::Flat);
        assert_eq!(strat_bull.evaluate(&bull_klines, 60).direction, SignalDirection::Long);

        let mut bear_klines = sample_klines(n);
        for (i, k) in bear_klines.iter_mut().enumerate() {
            let p = if i < 50 { 200.0 } else { 150.0 };
            k.open = p;
            k.close = p;
            k.high = p + 0.5;
            k.low = p - 0.5;
        }
        let mut strat_bear = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_bear.set_cached_predictions(preds);
        assert_eq!(strat_bear.evaluate(&bear_klines, 60).direction, SignalDirection::Flat);
    }

    #[test]
    fn test_mr_align_macro_blocks_counter_entries_and_allows_existing_exit() {
        let n = 80;
        let mut bull_klines = sample_klines(n);
        for i in 1..60 {
            let prev = bull_klines[i - 1].close;
            let delta = if i % 2 == 0 { 0.002 } else { -0.001 };
            bull_klines[i].close = prev * (1.0 + delta);
            bull_klines[i].open = prev;
            bull_klines[i].high = bull_klines[i].close.max(prev) + 0.3;
            bull_klines[i].low = bull_klines[i].close.min(prev) - 0.3;
        }
        bull_klines[60].close = bull_klines[59].close * 1.15;
        bull_klines[60].open = bull_klines[60].close + 0.3;
        bull_klines[60].high = bull_klines[60].open + 0.5;
        bull_klines[61].close = bull_klines[60].close * 0.99;
        bull_klines[62].close = bull_klines[58].close * 0.96;
        bull_klines[62].low = bull_klines[62].close - 0.5;

        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), true);
        cfg.macro_ema_window = Some(40);
        cfg.mr_align_macro = true;
        cfg.mr_exit_z = 0.0;

        let mut strat_bull = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_bull.set_cached_predictions(vec![0.0; n]);
        let h60 = strat_bull.evaluate_hedge(&bull_klines, 60);
        assert_eq!(h60.short, HedgeLegAction::Close);

        let mut strat_active_short =
            TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_active_short.set_cached_predictions(vec![0.0; n]);
        strat_active_short.hedge_short_active = true;
        let h61 = strat_active_short.evaluate_hedge(&bull_klines, 61);
        assert!(matches!(h61.short, HedgeLegAction::OpenOrKeep { .. }));
        let h62 = strat_active_short.evaluate_hedge(&bull_klines, 62);
        assert_eq!(h62.short, HedgeLegAction::Close);

        let mut bear_klines = sample_klines(n);
        for i in 0..60 {
            let p = if i < 45 { 150.0 } else { 120.0 + ((i % 2) as f64) * 0.4 };
            bear_klines[i].open = p;
            bear_klines[i].close = p;
            bear_klines[i].high = p + 0.5;
            bear_klines[i].low = p - 0.5;
        }
        bear_klines[60].close = bear_klines[59].close * 0.85;
        bear_klines[60].open = bear_klines[60].close - 0.3;
        bear_klines[60].low = bear_klines[60].open - 0.5;
        bear_klines[61].close = bear_klines[60].close * 1.01;
        bear_klines[62].close = bear_klines[59].close * 1.03;

        let mut strat_bear = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_bear.set_cached_predictions(vec![0.0; n]);
        let hb60 = strat_bear.evaluate_hedge(&bear_klines, 60);
        assert_eq!(hb60.long, HedgeLegAction::Close);

        let mut strat_active_long =
            TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_active_long.set_cached_predictions(vec![0.0; n]);
        strat_active_long.hedge_long_active = true;
        let hb61 = strat_active_long.evaluate_hedge(&bear_klines, 61);
        assert!(matches!(hb61.long, HedgeLegAction::OpenOrKeep { .. }));
        let hb62 = strat_active_long.evaluate_hedge(&bear_klines, 62);
        assert_eq!(hb62.long, HedgeLegAction::Close);
    }

    #[test]
    fn test_bear_short_size_mult_applies_only_to_short_in_bear_after_warmup() {
        let n = 80;
        let mut bear_klines = sample_klines(n);
        for (i, k) in bear_klines.iter_mut().enumerate() {
            let p = if i < 50 { 200.0 } else { 150.0 };
            k.open = p;
            k.close = p;
            k.high = p + 0.5;
            k.low = p - 0.5;
        }

        let mut cfg = TreeBoostHedgeConfig::for_timeframe(None, true);
        cfg.macro_ema_window = Some(40);
        cfg.bear_short_size_mult = Some(2.5);
        cfg.vol_target_pct = None;
        cfg.min_hold_bars = 1;
        cfg.mr_block_against_primary = true;

        let mut preds_short = vec![0.0; n];
        preds_short[38] = -0.005;
        preds_short[60] = -0.005;

        let mut strat_enabled = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_enabled.set_cached_predictions(preds_short.clone());
        let h38 = strat_enabled.evaluate_hedge(&bear_klines, 38);
        assert!(matches!(
            h38.short,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 1.0).abs() < 1e-9
        ));
        let h60 = strat_enabled.evaluate_hedge(&bear_klines, 60);
        assert!(matches!(
            h60.short,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 2.5).abs() < 1e-9
        ));

        let mut cfg_disabled = cfg;
        cfg_disabled.enabled = false;
        let mut strat_disabled =
            TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_disabled);
        strat_disabled.set_cached_predictions(preds_short.clone());
        let hd60 = strat_disabled.evaluate_hedge(&bear_klines, 60);
        assert!(matches!(
            hd60.short,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 2.5).abs() < 1e-9
        ));

        let mut preds_long = vec![0.0; n];
        preds_long[60] = 0.005;
        let mut strat_long = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_long.set_cached_predictions(preds_long);
        let hl60 = strat_long.evaluate_hedge(&bear_klines, 60);
        assert!(matches!(
            hl60.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 1.0).abs() < 1e-9
        ));

        let mut bull_klines = sample_klines(n);
        for k in &mut bull_klines {
            k.open = 200.0;
            k.close = 200.0;
            k.high = 200.5;
            k.low = 199.5;
        }
        let mut strat_bull = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_bull.set_cached_predictions(preds_short);
        let hb60 = strat_bull.evaluate_hedge(&bull_klines, 60);
        assert!(matches!(
            hb60.short,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 1.0).abs() < 1e-9
        ));
    }

    #[test]
    fn test_mr_cooldown_blocks_reentry_for_exact_bars_and_respects_cache() {
        let mut klines = sample_klines(50);
        for i in 1..36 {
            let prev = klines[i - 1].close;
            let delta = if i % 2 == 0 { 0.002 } else { -0.001 };
            klines[i].close = prev * (1.0 + delta);
            klines[i].open = prev;
            klines[i].high = klines[i].close.max(prev) + 0.3;
            klines[i].low = klines[i].close.min(prev) - 0.3;
        }
        klines[36].close = klines[35].close;
        for idx in 37..=40 {
            klines[idx].close = klines[36].close * 0.88;
            klines[idx].open = klines[idx].close - 0.3;
            klines[idx].low = klines[idx].open - 0.5;
            klines[idx].high = klines[idx].close + 0.3;
        }

        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), true);
        cfg.macro_ema_window = None;
        cfg.mr_max_ker = None;
        cfg.mr_cooldown_bars = 2;
        let mut strat = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat.set_cached_predictions(vec![0.0; 50]);

        let h37 = strat.evaluate_hedge(&klines, 37);
        assert!(matches!(h37.long, HedgeLegAction::OpenOrKeep { .. }));
        assert!(strat.hedge_long_active);

        strat.sync_open_legs(false, false);
        assert!(!strat.hedge_long_active);
        assert_eq!(strat.mr_cooldown_left, 2);

        let h38 = strat.evaluate_hedge(&klines, 38);
        assert_eq!(h38.long, HedgeLegAction::Close);
        assert_eq!(strat.mr_cooldown_left, 1);

        let h38_cached = strat.evaluate_hedge(&klines, 38);
        assert_eq!(h38_cached.long, HedgeLegAction::Close);
        assert_eq!(strat.mr_cooldown_left, 1);

        let h39 = strat.evaluate_hedge(&klines, 39);
        assert_eq!(h39.long, HedgeLegAction::Close);
        assert_eq!(strat.mr_cooldown_left, 0);

        let h40 = strat.evaluate_hedge(&klines, 40);
        assert!(matches!(h40.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(strat.mr_cooldown_left, 0);
    }

    #[test]
    fn test_mr_leg_keeps_full_size_when_unaligned() {
        let n = 80;
        let mut bear_klines = sample_klines(n);
        for i in 0..60 {
            let p = if i < 45 {
                150.0
            } else {
                120.0 + ((i % 2) as f64) * 0.4
            };
            bear_klines[i].open = p;
            bear_klines[i].close = p;
            bear_klines[i].high = p + 0.5;
            bear_klines[i].low = p - 0.5;
        }
        bear_klines[60].close = bear_klines[59].close * 0.85;
        bear_klines[60].open = bear_klines[60].close - 0.3;
        bear_klines[60].low = bear_klines[60].open - 0.5;

        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), true);
        cfg.macro_ema_window = Some(40);
        cfg.counter_macro_size_mult = Some(0.35);
        cfg.mr_align_macro = false;
        cfg.mr_vol_target_pct = None;
        cfg.mr_max_ker = None;
        cfg.hedge_size_mult = 1.2;

        let mut strat_unaligned = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg);
        strat_unaligned.set_cached_predictions(vec![0.0; n]);
        let h60 = strat_unaligned.evaluate_hedge(&bear_klines, 60);
        assert!(matches!(
            h60.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 1.2).abs() < 1e-9
        ));

        let mut cfg_no_macro = cfg;
        cfg_no_macro.macro_ema_window = Some(70);
        let mut strat_warmup =
            TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_no_macro);
        strat_warmup.set_cached_predictions(vec![0.0; n]);
        let hw60 = strat_warmup.evaluate_hedge(&bear_klines, 60);
        assert!(matches!(
            hw60.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 1.2).abs() < 1e-9
        ));

        let mut cfg_aligned = cfg;
        cfg_aligned.mr_align_macro = true;
        let mut strat_aligned =
            TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_aligned);
        strat_aligned.set_cached_predictions(vec![0.0; n]);
        strat_aligned.hedge_long_active = true;
        let ha60 = strat_aligned.evaluate_hedge(&bear_klines, 60);
        assert!(matches!(
            ha60.long,
            HedgeLegAction::OpenOrKeep { size_multiplier, .. } if (size_multiplier - 1.2).abs() < 1e-9
        ));
    }

    #[test]
    fn test_evaluate_hedge_returns_flat_during_timeframe_warmup_and_updates_macro_ema() {
        let n = D1FeatureMatrix::WARMUP_BARS + 5;
        let mut klines = sample_klines(n);
        for i in 1..n {
            let prev = klines[i - 1].close;
            let delta = if i % 2 == 0 { 0.002 } else { -0.001 };
            klines[i].close = prev * (1.0 + delta);
            klines[i].open = prev;
            klines[i].high = klines[i].close.max(prev) + 0.3;
            klines[i].low = klines[i].close.min(prev) - 0.3;
        }
        klines[50].close = klines[49].close * 0.85;
        klines[50].open = klines[50].close - 0.3;
        klines[50].low = klines[50].open - 0.5;
        klines[105].close = klines[104].close * 0.85;
        klines[105].open = klines[105].close - 0.3;
        klines[105].low = klines[105].open - 0.5;

        let mut cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), true);
        cfg.macro_ema_window = Some(20);
        cfg.mr_max_ker = None;
        cfg.mr_align_macro = false;
        let mut strat = TreeBoostStrategy::new(sample_trained_model())
            .with_timeframe(Some(Timeframe::D1))
            .with_hedge_config(cfg);
        let mut preds = vec![0.0; n];
        preds[50] = 0.005;
        strat.set_cached_predictions(preds);

        let h50 = strat.evaluate_hedge(&klines, 50);
        assert_eq!(h50.long, HedgeLegAction::Close);
        assert_eq!(h50.short, HedgeLegAction::Close);
        assert!(!strat.hedge_long_active);
        assert!(!strat.hedge_short_active);
        assert_eq!(strat.macro_ema_last_idx, Some(50));
        assert!(strat.macro_ema_value.is_some());

        let h105 = strat.evaluate_hedge(&klines, 105);
        assert!(matches!(h105.long, HedgeLegAction::OpenOrKeep { .. }));
        assert_eq!(strat.macro_ema_last_idx, Some(105));
    }

    #[test]
    fn test_strategy_fixes_reversals_slot_collision_mr_clamp_and_warmup_end() {
        let strat_m15 = TreeBoostStrategy::new(sample_trained_model())
            .with_timeframe(Some(Timeframe::M15))
            .with_hedge_enabled(true);
        assert_eq!(
            strat_m15.hedge_config(),
            TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::M15), true)
        );

        let mut cfg_disabled = TreeBoostHedgeConfig::for_timeframe(None, false);
        cfg_disabled.vol_target_pct = None;
        let mut strat_disabled = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_disabled);
        let klines = sample_klines(45);
        strat_disabled.set_cached_predictions(vec![0.0; 45]);
        let _ = strat_disabled.evaluate_hedge(&klines, 36);
        assert_eq!(strat_disabled.last_hedge_idx, Some(36));

        let mut cfg_rev = TreeBoostHedgeConfig::for_timeframe(None, true);
        cfg_rev.macro_ema_window = Some(20);
        cfg_rev.counter_macro_size_mult = Some(0.0);
        cfg_rev.min_hold_bars = 1;
        let mut bull_klines = sample_klines(50);
        for k in &mut bull_klines {
            k.open = 200.0;
            k.close = 200.0;
            k.high = 200.5;
            k.low = 199.5;
        }
        bull_klines[40].close = 210.0;
        let mut strat_rev = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_rev);
        let mut preds_rev = vec![0.0; 50];
        preds_rev[39] = 0.005;
        preds_rev[40] = -0.005;
        strat_rev.set_cached_predictions(preds_rev);
        assert_eq!(strat_rev.evaluate(&bull_klines, 39).direction, SignalDirection::Long);
        assert_eq!(strat_rev.evaluate(&bull_klines, 40).direction, SignalDirection::Flat);

        let mut cfg_mr = TreeBoostHedgeConfig::for_timeframe(None, true);
        cfg_mr.max_sl_pct = Some(0.02);
        cfg_mr.hedge_sl_atr_mult = 5.0;
        cfg_mr.mr_cooldown_bars = 3;
        let mut strat_mr = TreeBoostStrategy::new(sample_trained_model()).with_hedge_config(cfg_mr);
        let mr_act = strat_mr.mr_leg(true, 100.0, Some(2.0), Some(-2.0), 1.5);
        assert!(matches!(
            mr_act,
            HedgeLegAction::OpenOrKeep { stop_loss_price: Some(sl), .. } if (sl - 98.0).abs() < 1e-9
        ));
        assert_eq!(strat_mr.mr_leg(true, f64::NAN, Some(2.0), Some(-2.0), 1.5), HedgeLegAction::Close);

        strat_mr.hedge_long_active = true;
        let mut preds_slot = vec![0.0; 50];
        preds_slot[36] = 0.005;
        strat_mr.set_cached_predictions(preds_slot);
        strat_mr.hedge_long_active = true;
        let h_slot = strat_mr.evaluate_hedge(&klines, 36);
        assert!(matches!(h_slot.long, HedgeLegAction::OpenOrKeep { .. }));
        assert!(strat_mr.hedge_long_active);
        strat_mr.sync_open_legs(false, false);
        assert!(!strat_mr.hedge_long_active);
        assert_eq!(strat_mr.mr_cooldown_left, 3);

        strat_mr.primary_cooldown_left = 4;
        strat_mr.mr_cooldown_left = 3;
        strat_mr.hedge_long_active = true;
        strat_mr.hedge_short_active = true;
        Strategy::on_warmup_end(&mut strat_mr);
        assert_eq!(strat_mr.primary_cooldown_left, 0);
        assert_eq!(strat_mr.mr_cooldown_left, 0);
        assert_eq!(strat_mr.decision.current_direction(), SignalDirection::Flat);
        assert!(!strat_mr.hedge_long_active);
        assert!(!strat_mr.hedge_short_active);
    }
}
