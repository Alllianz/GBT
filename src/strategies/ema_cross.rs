use crate::backtest::Strategy;
use crate::features::TechnicalIndicators;
use crate::types::{Kline, Signal, SignalDirection};

/// Estrategia de cruce de medias móviles exponenciales causales (EMA Fast vs Slow).
/// Cumple estrictamente t <= T sin ningún tipo de Look-Ahead Bias.
pub struct EmaCrossoverStrategy {
    name: String,
    fast_period: usize,
    slow_period: usize,
    cached_fast: Option<Vec<f64>>,
    cached_slow: Option<Vec<f64>>,
    last_eval_idx: Option<usize>,
}

impl EmaCrossoverStrategy {
    pub fn new(fast_period: usize, slow_period: usize) -> Self {
        Self {
            name: format!("EMA_Cross_{}_{}", fast_period, slow_period),
            fast_period,
            slow_period,
            cached_fast: None,
            cached_slow: None,
            last_eval_idx: None,
        }
    }

    pub fn clear_cache(&mut self) {
        self.cached_fast = None;
        self.cached_slow = None;
        self.last_eval_idx = None;
    }
}

impl Strategy for EmaCrossoverStrategy {
    fn name(&self) -> &str {
        &self.name
    }

    fn clear_cache(&mut self) {
        EmaCrossoverStrategy::clear_cache(self);
    }

    fn evaluate(&mut self, history: &[Kline], current_idx: usize) -> Signal {
        if current_idx >= history.len() {
            return Signal::flat(0);
        }
        let current_ts = history[current_idx].timestamp;

        if self.fast_period == 0
            || self.slow_period == 0
            || self.fast_period >= self.slow_period
        {
            return Signal::flat(current_ts);
        }

        if self.last_eval_idx.is_some_and(|prev| current_idx < prev) {
            self.clear_cache();
        }

        if current_idx < self.slow_period + 1 {
            self.last_eval_idx = Some(current_idx);
            return Signal::flat(current_ts);
        }

        let causal_history = &history[..=current_idx];
        let mut fast = self.cached_fast.take().unwrap_or_default();
        let mut slow = self.cached_slow.take().unwrap_or_default();

        if fast.is_empty() || slow.is_empty() {
            let closes: Vec<f64> = causal_history.iter().map(|k| k.close).collect();
            fast = TechnicalIndicators::ema(&closes, self.fast_period);
            slow = TechnicalIndicators::ema(&closes, self.slow_period);
        } else {
            let k_fast = 2.0 / (self.fast_period as f64 + 1.0);
            let k_slow = 2.0 / (self.slow_period as f64 + 1.0);
            while fast.len() <= current_idx && fast.len() < causal_history.len() {
                let idx = fast.len();
                let close = causal_history[idx].close;
                let prev_fast = fast.last().copied().unwrap_or(0.0);
                let next_fast = if close.is_finite() {
                    let cand = close * k_fast + prev_fast * (1.0 - k_fast);
                    if cand.is_finite() {
                        cand
                    } else {
                        prev_fast
                    }
                } else {
                    prev_fast
                };
                fast.push(next_fast);
            }
            while slow.len() <= current_idx && slow.len() < causal_history.len() {
                let idx = slow.len();
                let close = causal_history[idx].close;
                let prev_slow = slow.last().copied().unwrap_or(0.0);
                let next_slow = if close.is_finite() {
                    let cand = close * k_slow + prev_slow * (1.0 - k_slow);
                    if cand.is_finite() {
                        cand
                    } else {
                        prev_slow
                    }
                } else {
                    prev_slow
                };
                slow.push(next_slow);
            }
        }

        let can_eval = current_idx < fast.len() && current_idx < slow.len() && current_idx >= 1;
        let sig = if !can_eval {
            Signal::flat(current_ts)
        } else {
            let f_c = fast[current_idx];
            let s_c = slow[current_idx];
            let f_p = fast[current_idx - 1];
            let s_p = slow[current_idx - 1];

            if !f_c.is_finite() || !s_c.is_finite() || !f_p.is_finite() || !s_p.is_finite() {
                Signal::flat(current_ts)
            } else if f_p <= s_p && f_c > s_c {
                Signal::new(SignalDirection::Long, 1.0, current_ts)
            } else if f_p >= s_p && f_c < s_c {
                Signal::new(SignalDirection::Short, 1.0, current_ts)
            } else if f_c > s_c {
                Signal::new(SignalDirection::Long, 0.5, current_ts)
            } else {
                Signal::new(SignalDirection::Short, 0.5, current_ts)
            }
        };

        self.cached_fast = Some(fast);
        self.cached_slow = Some(slow);
        self.last_eval_idx = Some(current_idx);
        sig
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_klines(closes: &[f64]) -> Vec<Kline> {
        closes
            .iter()
            .enumerate()
            .map(|(i, &c)| Kline {
                timestamp: (i as i64) * 3_600_000,
                open: c,
                high: c + 1.0,
                low: c - 1.0,
                close: c,
                volume: 100.0,
            })
            .collect()
    }

    #[test]
    fn test_ema_cross_oob_index_returns_flat() {
        let mut strat = EmaCrossoverStrategy::new(5, 10);
        let sig = strat.evaluate(&[], 0);
        assert_eq!(sig.direction, SignalDirection::Flat);
    }

    #[test]
    fn test_ema_cross_invalid_periods_and_causal_backward_jump() {
        let klines = make_klines(&[
            100.0, 101.0, 102.0, 101.0, 100.0, 99.0, 100.0, 102.0, 105.0, 108.0, 112.0, 115.0,
            118.0, 120.0,
        ]);
        let mut invalid = EmaCrossoverStrategy::new(10, 5);
        assert_eq!(invalid.evaluate(&klines, 12).direction, SignalDirection::Flat);

        let mut s1 = EmaCrossoverStrategy::new(3, 6);
        let mut mutated = klines.clone();
        mutated[13].close = 1.0;
        let mut s2 = EmaCrossoverStrategy::new(3, 6);
        for i in 0..=12 {
            assert_eq!(s1.evaluate(&klines, i), s2.evaluate(&mutated, i));
        }
        let sig10_first = s1.evaluate(&klines, 10);
        let sig10_after_jump = s1.evaluate(&klines, 10);
        assert_eq!(sig10_first, sig10_after_jump);
    }
}
