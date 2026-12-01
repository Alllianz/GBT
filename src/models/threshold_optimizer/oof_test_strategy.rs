use crate::backtest::Strategy;
use crate::models::treeboost_signal_decision::{
    build_vol_scaled_primary_hedge_signal_with_atr, clamp_signal_max_sl,
};
use crate::models::{TreeBoostHedgeConfig, TreeBoostMrIndicators, TreeBoostSignalDecision};
use crate::types::{HedgeLegAction, HedgeSignal, Kline, Signal, SignalDirection};

pub struct OofTestStrategy<'a> {
    pub predictions: &'a [f64],
    pub long_th: f64,
    pub short_th: f64,
    pub warmup_bars: usize,
    pub hedge_config: TreeBoostHedgeConfig,
    pub decision: TreeBoostSignalDecision,
    primary_cooldown_left: usize,
    last_eval_idx: Option<usize>,
    last_eval_signal: Option<Signal>,
    last_eval_scaled: bool,
    macro_ema_value: Option<f64>,
    macro_ema_last_idx: Option<usize>,
}

impl<'a> OofTestStrategy<'a> {
    pub fn new(
        predictions: &'a [f64],
        long_th: f64,
        short_th: f64,
        warmup_bars: usize,
        hedge_config: TreeBoostHedgeConfig,
    ) -> Self {
        Self {
            predictions,
            long_th,
            short_th,
            warmup_bars,
            hedge_config,
            decision: TreeBoostSignalDecision::new(),
            primary_cooldown_left: 0,
            last_eval_idx: None,
            last_eval_signal: None,
            last_eval_scaled: false,
            macro_ema_value: None,
            macro_ema_last_idx: None,
        }
    }

    fn reset_runtime_state(&mut self) {
        self.decision.reset();
        self.primary_cooldown_left = 0;
        self.last_eval_idx = None;
        self.last_eval_signal = None;
        self.last_eval_scaled = false;
        self.macro_ema_value = None;
        self.macro_ema_last_idx = None;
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
            _ => (history[0].close, 1),
        };
        for k in start_idx..=current_idx {
            let c = history[k].close;
            if c.is_finite() {
                ema = alpha * c + (1.0 - alpha) * ema;
            }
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
                    && close > ema =>
            {
                self.long_th * scale
            }
            _ => self.long_th,
        }
    }

    fn effective_short_threshold(
        &self,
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
                    && close < ema =>
            {
                self.short_th * scale
            }
            _ => self.short_th,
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

    fn evaluate_primary(
        &mut self,
        history: &[Kline],
        current_idx: usize,
        scale_thresholds: bool,
    ) -> Signal {
        if current_idx >= history.len() {
            self.reset_runtime_state();
            return Signal::flat(0);
        }
        if self.last_eval_idx.is_some_and(|prev| current_idx < prev) {
            self.reset_runtime_state();
        }
        if self.last_eval_idx == Some(current_idx) && self.last_eval_scaled == scale_thresholds {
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
        let ker_window = self.hedge_config.ker_window.unwrap_or(20);
        let atr_window = self.hedge_config.atr_window.unwrap_or(14);

        let sig = if current_idx >= self.predictions.len() || current_idx < self.warmup_bars {
            self.decision.reset();
            Signal::flat(ts)
        } else if cooldown_blocked {
            Signal::flat(ts)
        } else if self.decision.current_direction() == SignalDirection::Flat
            && self.hedge_config.primary_min_ker.is_some_and(|min_k| {
                TreeBoostMrIndicators::kaufman_er(history, current_idx, ker_window)
                    .is_some_and(|k| k < min_k)
            })
        {
            Signal::flat(ts)
        } else {
            let prev_state_was_flat = self.decision.current_direction() == SignalDirection::Flat;
            let close = history[current_idx].close;
            let (long_th, short_th) = if scale_thresholds {
                (
                    self.effective_long_threshold(close, current_idx, macro_ema),
                    self.effective_short_threshold(close, current_idx, macro_ema),
                )
            } else {
                (self.long_th, self.short_th)
            };
            let pred = self.predictions[current_idx];
            let step_sig = self.decision.step_with_profit_lock_with_atr(
                history,
                current_idx,
                pred,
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
            let blocked_counter_macro = prev_state_was_flat
                && self.is_counter_macro(step_sig.direction, close, current_idx, macro_ema)
                && self
                    .hedge_config
                    .counter_macro_size_mult
                    .is_some_and(|m| m <= 0.0);
            if blocked_counter_macro {
                self.decision.reset();
                Signal::flat(ts)
            } else {
                clamp_signal_max_sl(step_sig, close, self.hedge_config.max_sl_pct)
            }
        };

        self.last_eval_idx = Some(current_idx);
        self.last_eval_signal = Some(sig.clone());
        self.last_eval_scaled = scale_thresholds;
        sig
    }
}

impl<'a> Strategy for OofTestStrategy<'a> {
    fn name(&self) -> &str {
        "OofTestStrategy"
    }

    fn clear_cache(&mut self) {
        self.reset_runtime_state();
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
        if invalidated {
            self.last_eval_idx = None;
            self.last_eval_signal = None;
        }
    }

    fn evaluate(&mut self, history: &[Kline], current_idx: usize) -> Signal {
        self.evaluate_primary(history, current_idx, false)
    }

    fn evaluate_hedge(&mut self, history: &[Kline], current_idx: usize) -> HedgeSignal {
        let atr_window = self.hedge_config.atr_window.unwrap_or(14);
        let primary = self.evaluate_primary(history, current_idx, true);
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
        }
        hedge_sig
    }
}
