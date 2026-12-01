use serde::{Deserialize, Serialize};
use crate::types::Timeframe;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TreeBoostHedgeConfig {
    pub enabled: bool,
    pub hedge_size_mult: f64,
    pub hedge_entry_z: f64,
    pub hedge_sl_atr_mult: f64,
    pub hedge_tp_atr_mult: f64,
    pub primary_sl_atr_mult: f64,
    pub min_hold_bars: usize,
    pub mr_rsi_low: f64,
    pub mr_rsi_high: f64,
    pub primary_tp_atr_mult: Option<f64>,
    pub trailing_atr_mult: Option<f64>,
    pub trail_activate_atr_mult: Option<f64>,
    pub vol_target_pct: Option<f64>,
    pub max_sl_pct: Option<f64>,
    pub mr_require_rejection: bool,
    pub hysteresis_frac: f64,
    pub mr_exit_z: f64,
    pub mr_max_ker: Option<f64>,
    pub mr_block_against_primary: bool,
    pub primary_min_ker: Option<f64>,
    pub primary_cooldown_bars: usize,
    #[serde(default)]
    pub mr_cooldown_bars: usize,
    pub mr_vol_target_pct: Option<f64>,
    pub vol_min_mult: f64,
    pub vol_max_mult: f64,
    pub atr_window: Option<usize>,
    pub bb_window: Option<usize>,
    pub rsi_window: Option<usize>,
    pub ker_window: Option<usize>,
    pub macro_ema_window: Option<usize>,
    pub counter_macro_size_mult: Option<f64>,
    pub mr_align_macro: bool,
    pub bear_short_th_scale: Option<f64>,
    pub bear_short_size_mult: Option<f64>,
    #[serde(default)]
    pub bull_long_th_scale: Option<f64>,
}

impl Default for TreeBoostHedgeConfig {
    fn default() -> Self {
        Self::for_timeframe(None, false)
    }
}

impl TreeBoostHedgeConfig {
    pub fn for_timeframe(tf: Option<Timeframe>, enabled: bool) -> Self {
        if matches!(tf, Some(Timeframe::D1)) {
            return Self {
                enabled,
                hedge_size_mult: 1.2,
                hedge_entry_z: 1.50,
                hedge_sl_atr_mult: 1.4,
                hedge_tp_atr_mult: 2.4,
                primary_sl_atr_mult: 1.5,
                min_hold_bars: 2,
                mr_rsi_low: 36.0,
                mr_rsi_high: 64.0,
                primary_tp_atr_mult: None,
                trailing_atr_mult: Some(1.6),
                trail_activate_atr_mult: Some(1.7),
                vol_target_pct: Some(0.0125),
                max_sl_pct: Some(0.023),
                mr_require_rejection: true,
                hysteresis_frac: 0.25,
                mr_exit_z: 0.0,
                mr_max_ker: Some(0.45),
                mr_block_against_primary: true,
                primary_min_ker: Some(0.25),
                primary_cooldown_bars: 1,
                mr_cooldown_bars: 2,
                mr_vol_target_pct: Some(0.009),
                vol_min_mult: 0.35,
                vol_max_mult: 1.25,
                atr_window: None,
                bb_window: None,
                rsi_window: None,
                ker_window: None,
                macro_ema_window: Some(100),
                counter_macro_size_mult: Some(0.50),
                mr_align_macro: false,
                bear_short_th_scale: Some(0.55),
                bear_short_size_mult: Some(1.15),
                bull_long_th_scale: None,
            };
        }
        if matches!(tf, Some(Timeframe::H4)) && enabled {
            return Self {
                enabled: true,
                hedge_size_mult: 3.50,
                hedge_entry_z: 1.28,
                hedge_sl_atr_mult: 1.40,
                hedge_tp_atr_mult: 4.2,
                primary_sl_atr_mult: 1.40,
                min_hold_bars: 5,
                mr_rsi_low: 31.0,
                mr_rsi_high: 69.0,
                primary_tp_atr_mult: None,
                trailing_atr_mult: None,
                trail_activate_atr_mult: None,
                vol_target_pct: Some(0.008),
                max_sl_pct: Some(0.025),
                mr_require_rejection: true,
                hysteresis_frac: 0.25,
                mr_exit_z: 0.7,
                mr_max_ker: Some(0.42),
                mr_block_against_primary: true,
                primary_min_ker: Some(0.18),
                primary_cooldown_bars: 2,
                mr_cooldown_bars: 0,
                mr_vol_target_pct: Some(0.016),
                vol_min_mult: 0.20,
                vol_max_mult: 1.60,
                atr_window: None,
                bb_window: None,
                rsi_window: None,
                ker_window: None,
                macro_ema_window: None,
                counter_macro_size_mult: None,
                mr_align_macro: false,
                bear_short_th_scale: None,
                bear_short_size_mult: None,
                bull_long_th_scale: None,
            };
        }
        if matches!(tf, Some(Timeframe::H1)) {
            return Self {
                enabled,
                hedge_size_mult: 4.0,
                hedge_entry_z: 2.20,
                hedge_sl_atr_mult: 2.0,
                hedge_tp_atr_mult: 6.5,
                primary_sl_atr_mult: 2.2,
                min_hold_bars: 12,
                mr_rsi_low: 35.0,
                mr_rsi_high: 65.0,
                primary_tp_atr_mult: None,
                trailing_atr_mult: None,
                trail_activate_atr_mult: None,
                vol_target_pct: Some(0.0012),
                max_sl_pct: Some(0.015),
                mr_require_rejection: true,
                hysteresis_frac: 0.35,
                mr_exit_z: 0.2,
                mr_max_ker: Some(0.18),
                mr_block_against_primary: true,
                primary_min_ker: Some(0.08),
                primary_cooldown_bars: 4,
                mr_cooldown_bars: 0,
                mr_vol_target_pct: Some(0.020),
                vol_min_mult: 0.05,
                vol_max_mult: 0.75,
                atr_window: Some(32),
                bb_window: Some(60),
                rsi_window: Some(28),
                ker_window: Some(40),
                macro_ema_window: Some(350),
                counter_macro_size_mult: Some(0.05),
                mr_align_macro: false,
                bear_short_th_scale: Some(0.08),
                bear_short_size_mult: Some(4.6),
                bull_long_th_scale: None,
            };
        }
        if matches!(tf, Some(Timeframe::M15)) {
            if !enabled {
                return Self {
                    enabled: false,
                    hedge_size_mult: 4.0,
                    hedge_entry_z: 2.20,
                    hedge_sl_atr_mult: 2.0,
                    hedge_tp_atr_mult: 6.5,
                    primary_sl_atr_mult: 2.2,
                    min_hold_bars: 48,
                    mr_rsi_low: 35.0,
                    mr_rsi_high: 65.0,
                    primary_tp_atr_mult: None,
                    trailing_atr_mult: None,
                    trail_activate_atr_mult: None,
                    vol_target_pct: Some(0.0006),
                    max_sl_pct: Some(0.015),
                    mr_require_rejection: true,
                    hysteresis_frac: 0.35,
                    mr_exit_z: 0.2,
                    mr_max_ker: Some(0.18),
                    mr_block_against_primary: true,
                    primary_min_ker: Some(0.08),
                    primary_cooldown_bars: 16,
                    mr_cooldown_bars: 0,
                    mr_vol_target_pct: Some(0.020),
                    vol_min_mult: 0.05,
                    vol_max_mult: 0.75,
                    atr_window: Some(128),
                    bb_window: Some(240),
                    rsi_window: Some(112),
                    ker_window: Some(160),
                    macro_ema_window: Some(1400),
                    counter_macro_size_mult: Some(0.05),
                    mr_align_macro: false,
                    bear_short_th_scale: Some(0.08),
                    bear_short_size_mult: Some(4.6),
                    bull_long_th_scale: None,
                };
            }
            return Self {
                enabled,
                hedge_size_mult: 3.8,
                hedge_entry_z: 1.95,
                hedge_sl_atr_mult: 3.3,
                hedge_tp_atr_mult: 19.0,
                primary_sl_atr_mult: 3.3,
                min_hold_bars: 56,
                mr_rsi_low: 38.0,
                mr_rsi_high: 62.0,
                primary_tp_atr_mult: None,
                trailing_atr_mult: None,
                trail_activate_atr_mult: None,
                vol_target_pct: Some(0.00018),
                max_sl_pct: Some(0.0115),
                mr_require_rejection: true,
                hysteresis_frac: 0.32,
                mr_exit_z: 0.25,
                mr_max_ker: Some(0.24),
                mr_block_against_primary: true,
                primary_min_ker: Some(0.065),
                primary_cooldown_bars: 11,
                mr_cooldown_bars: 0,
                mr_vol_target_pct: Some(0.0042),
                vol_min_mult: 0.08,
                vol_max_mult: 0.26,
                atr_window: Some(139),
                bb_window: Some(130),
                rsi_window: Some(30),
                ker_window: Some(80),
                macro_ema_window: Some(2138),
                counter_macro_size_mult: Some(0.10),
                mr_align_macro: true,
                bear_short_th_scale: Some(0.20),
                bear_short_size_mult: Some(3.00),
                bull_long_th_scale: Some(0.80),
            };
        }
        let min_hold_bars = match tf {
            Some(Timeframe::D1 | Timeframe::D3 | Timeframe::W1) => 3,
            Some(Timeframe::H2 | Timeframe::H4 | Timeframe::H6 | Timeframe::H8 | Timeframe::H12) => 6,
            Some(Timeframe::H1) => 8,
            Some(_) => 8,
            None => 3,
        };
        let primary_sl_atr_mult = match tf {
            Some(Timeframe::D1 | Timeframe::D3 | Timeframe::W1) => 2.2,
            Some(Timeframe::H2 | Timeframe::H4 | Timeframe::H6 | Timeframe::H8 | Timeframe::H12) => 2.2,
            Some(Timeframe::H1) => 2.2,
            Some(_) => 2.2,
            None => 2.2,
        };
        let (
            hedge_size_mult,
            hedge_entry_z,
            hedge_sl_atr_mult,
            hedge_tp_atr_mult,
            mr_rsi_low,
            mr_rsi_high,
            vol_target_pct,
            max_sl_pct,
        ) = match tf {
            Some(Timeframe::H2 | Timeframe::H4 | Timeframe::H6 | Timeframe::H8 | Timeframe::H12) => (
                0.35,
                2.35,
                1.4,
                2.6,
                28.0,
                72.0,
                Some(0.015),
                Some(0.028),
            ),
            _ => (0.40, 2.0, 1.5, 2.0, 32.0, 68.0, None, None),
        };
        Self {
            enabled,
            hedge_size_mult,
            hedge_entry_z,
            hedge_sl_atr_mult,
            hedge_tp_atr_mult,
            primary_sl_atr_mult,
            min_hold_bars,
            mr_rsi_low,
            mr_rsi_high,
            primary_tp_atr_mult: None,
            trailing_atr_mult: None,
            trail_activate_atr_mult: None,
            vol_target_pct,
            max_sl_pct,
            mr_require_rejection: true,
            hysteresis_frac: 0.25,
            mr_exit_z: 0.0,
            mr_max_ker: None,
            mr_block_against_primary: false,
            primary_min_ker: None,
            primary_cooldown_bars: 0,
            mr_cooldown_bars: 0,
            mr_vol_target_pct: None,
            vol_min_mult: 0.35,
            vol_max_mult: 1.25,
            atr_window: None,
            bb_window: None,
            rsi_window: None,
            ker_window: None,
            macro_ema_window: None,
            counter_macro_size_mult: None,
            mr_align_macro: false,
            bear_short_th_scale: None,
            bear_short_size_mult: None,
            bull_long_th_scale: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_treeboost_hedge_config_presets() {
        let d1 = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), true);
        assert!(d1.enabled);
        assert_eq!(d1.min_hold_bars, 2);
        assert!((d1.primary_sl_atr_mult - 1.5).abs() < 1e-12);
        assert!((d1.hedge_size_mult - 1.2).abs() < 1e-12);
        assert!((d1.hedge_entry_z - 1.50).abs() < 1e-12);
        assert!((d1.hedge_sl_atr_mult - 1.4).abs() < 1e-12);
        assert!((d1.hedge_tp_atr_mult - 2.4).abs() < 1e-12);
        assert!((d1.mr_rsi_low - 36.0).abs() < 1e-12);
        assert!((d1.mr_rsi_high - 64.0).abs() < 1e-12);
        assert_eq!(d1.primary_tp_atr_mult, None);
        assert_eq!(d1.trailing_atr_mult, Some(1.6));
        assert_eq!(d1.trail_activate_atr_mult, Some(1.7));
        assert_eq!(d1.vol_target_pct, Some(0.0125));
        assert_eq!(d1.max_sl_pct, Some(0.023));
        assert!(d1.mr_require_rejection);
        assert!((d1.hysteresis_frac - 0.25).abs() < 1e-12);
        assert!((d1.mr_exit_z - 0.0).abs() < 1e-12);
        assert_eq!(d1.mr_max_ker, Some(0.45));
        assert!(d1.mr_block_against_primary);
        assert_eq!(d1.primary_min_ker, Some(0.25));
        assert_eq!(d1.primary_cooldown_bars, 1);
        assert_eq!(d1.mr_cooldown_bars, 2);
        assert_eq!(d1.mr_vol_target_pct, Some(0.009));
        assert!((d1.vol_min_mult - 0.35).abs() < 1e-12);
        assert!((d1.vol_max_mult - 1.25).abs() < 1e-12);
        assert_eq!(d1.atr_window, None);
        assert_eq!(d1.bb_window, None);
        assert_eq!(d1.rsi_window, None);
        assert_eq!(d1.ker_window, None);
        assert_eq!(d1.macro_ema_window, Some(100));
        assert_eq!(d1.counter_macro_size_mult, Some(0.50));
        assert!(!d1.mr_align_macro);
        assert_eq!(d1.bear_short_th_scale, Some(0.55));
        assert_eq!(d1.bear_short_size_mult, Some(1.15));
        assert_eq!(d1.bull_long_th_scale, None);

        let h4 = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::H4), false);
        assert!(!h4.enabled);
        assert_eq!(h4.min_hold_bars, 6);
        assert!((h4.primary_sl_atr_mult - 2.2).abs() < 1e-12);
        assert!((h4.hedge_size_mult - 0.35).abs() < 1e-12);
        assert!((h4.hedge_entry_z - 2.35).abs() < 1e-12);
        assert!((h4.hedge_sl_atr_mult - 1.4).abs() < 1e-12);
        assert!((h4.hedge_tp_atr_mult - 2.6).abs() < 1e-12);
        assert!((h4.mr_rsi_low - 28.0).abs() < 1e-12);
        assert!((h4.mr_rsi_high - 72.0).abs() < 1e-12);
        assert_eq!(h4.vol_target_pct, Some(0.015));
        assert_eq!(h4.max_sl_pct, Some(0.028));
        assert_eq!(h4.mr_vol_target_pct, None);
        assert!(h4.mr_require_rejection);
        assert!((h4.hysteresis_frac - 0.25).abs() < 1e-12);

        let h1 = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::H1), true);
        assert!(h1.enabled);
        assert_eq!(h1.min_hold_bars, 12);
        assert!((h1.primary_sl_atr_mult - 2.2).abs() < 1e-12);
        assert_eq!(h1.primary_tp_atr_mult, None);
        assert!((h1.hedge_size_mult - 4.0).abs() < 1e-12);
        assert!((h1.hedge_entry_z - 2.20).abs() < 1e-12);
        assert!((h1.hedge_sl_atr_mult - 2.0).abs() < 1e-12);
        assert!((h1.hedge_tp_atr_mult - 6.5).abs() < 1e-12);
        assert!((h1.mr_rsi_low - 35.0).abs() < 1e-12);
        assert!((h1.mr_rsi_high - 65.0).abs() < 1e-12);
        assert_eq!(h1.vol_target_pct, Some(0.0012));
        assert_eq!(h1.max_sl_pct, Some(0.015));
        assert!(h1.mr_require_rejection);
        assert!((h1.hysteresis_frac - 0.35).abs() < 1e-12);
        assert!((h1.mr_exit_z - 0.2).abs() < 1e-12);
        assert_eq!(h1.mr_max_ker, Some(0.18));
        assert!(h1.mr_block_against_primary);
        assert_eq!(h1.primary_min_ker, Some(0.08));
        assert_eq!(h1.primary_cooldown_bars, 4);
        assert_eq!(h1.mr_cooldown_bars, 0);
        assert_eq!(h1.trailing_atr_mult, None);
        assert_eq!(h1.trail_activate_atr_mult, None);
        assert_eq!(h1.mr_vol_target_pct, Some(0.020));
        assert!((h1.vol_min_mult - 0.05).abs() < 1e-12);
        assert!((h1.vol_max_mult - 0.75).abs() < 1e-12);
        assert_eq!(h1.atr_window, Some(32));
        assert_eq!(h1.bb_window, Some(60));
        assert_eq!(h1.rsi_window, Some(28));
        assert_eq!(h1.ker_window, Some(40));
        assert_eq!(h1.macro_ema_window, Some(350));
        assert_eq!(h1.counter_macro_size_mult, Some(0.05));
        assert!(!h1.mr_align_macro);
        assert_eq!(h1.bear_short_th_scale, Some(0.08));
        assert_eq!(h1.bear_short_size_mult, Some(4.6));
        assert_eq!(h1.bull_long_th_scale, None);

        let m15 = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::M15), true);
        assert!(m15.enabled);
        assert_eq!(m15.min_hold_bars, 56);
        assert!((m15.primary_sl_atr_mult - 3.3).abs() < 1e-12);
        assert_eq!(m15.primary_tp_atr_mult, None);
        assert!((m15.hedge_size_mult - 3.8).abs() < 1e-12);
        assert!((m15.hedge_entry_z - 1.95).abs() < 1e-12);
        assert!((m15.hedge_sl_atr_mult - 3.3).abs() < 1e-12);
        assert!((m15.hedge_tp_atr_mult - 19.0).abs() < 1e-12);
        assert!((m15.mr_rsi_low - 38.0).abs() < 1e-12);
        assert!((m15.mr_rsi_high - 62.0).abs() < 1e-12);
        assert_eq!(m15.vol_target_pct, Some(0.00018));
        assert_eq!(m15.max_sl_pct, Some(0.0115));
        assert!(m15.mr_require_rejection);
        assert!((m15.hysteresis_frac - 0.32).abs() < 1e-12);
        assert!((m15.mr_exit_z - 0.25).abs() < 1e-12);
        assert_eq!(m15.mr_max_ker, Some(0.24));
        assert!(m15.mr_block_against_primary);
        assert_eq!(m15.primary_min_ker, Some(0.065));
        assert_eq!(m15.primary_cooldown_bars, 11);
        assert_eq!(m15.mr_cooldown_bars, 0);
        assert_eq!(m15.trailing_atr_mult, None);
        assert_eq!(m15.trail_activate_atr_mult, None);
        assert_eq!(m15.mr_vol_target_pct, Some(0.0042));
        assert!((m15.vol_min_mult - 0.08).abs() < 1e-12);
        assert!((m15.vol_max_mult - 0.26).abs() < 1e-12);
        assert_eq!(m15.atr_window, Some(139));
        assert_eq!(m15.bb_window, Some(130));
        assert_eq!(m15.rsi_window, Some(30));
        assert_eq!(m15.ker_window, Some(80));
        assert_eq!(m15.macro_ema_window, Some(2138));
        assert_eq!(m15.counter_macro_size_mult, Some(0.10));
        assert!(m15.mr_align_macro);
        assert_eq!(m15.bear_short_th_scale, Some(0.20));
        assert_eq!(m15.bear_short_size_mult, Some(3.00));
        assert_eq!(m15.bull_long_th_scale, Some(0.80));

        let m15_cal = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::M15), false);
        assert!(!m15_cal.enabled);
        assert_eq!(m15_cal.min_hold_bars, 48);
        assert!((m15_cal.primary_sl_atr_mult - 2.2).abs() < 1e-12);
        assert_eq!(m15_cal.vol_target_pct, Some(0.0006));
        assert_eq!(m15_cal.max_sl_pct, Some(0.015));
        assert!((m15_cal.hysteresis_frac - 0.35).abs() < 1e-12);
        assert_eq!(m15_cal.primary_min_ker, Some(0.08));
        assert_eq!(m15_cal.primary_cooldown_bars, 16);
        assert!((m15_cal.vol_min_mult - 0.05).abs() < 1e-12);
        assert!((m15_cal.vol_max_mult - 0.75).abs() < 1e-12);
        assert_eq!(m15_cal.atr_window, Some(128));
        assert_eq!(m15_cal.bb_window, Some(240));
        assert_eq!(m15_cal.rsi_window, Some(112));
        assert_eq!(m15_cal.ker_window, Some(160));
        assert_eq!(m15_cal.macro_ema_window, Some(1400));
        assert_eq!(m15_cal.counter_macro_size_mult, Some(0.05));
        assert!(!m15_cal.mr_align_macro);
        assert_eq!(m15_cal.bear_short_th_scale, Some(0.08));
        assert_eq!(m15_cal.bear_short_size_mult, Some(4.6));
        assert_eq!(m15_cal.bull_long_th_scale, None);

        let none = TreeBoostHedgeConfig::default();
        assert!(!none.enabled);
        assert_eq!(none.min_hold_bars, 3);
        assert_eq!(none.primary_tp_atr_mult, None);
        assert_eq!(none.trailing_atr_mult, None);
        assert_eq!(none.trail_activate_atr_mult, None);
        assert_eq!(h4.trail_activate_atr_mult, None);
        assert_eq!(none.vol_target_pct, None);
        assert_eq!(none.max_sl_pct, None);
        assert_eq!(none.mr_vol_target_pct, None);
        assert!(none.mr_require_rejection);
        assert!((none.hysteresis_frac - 0.25).abs() < 1e-12);
        assert!((none.mr_exit_z - 0.0).abs() < 1e-12);
        assert_eq!(none.mr_max_ker, None);
        assert!(!none.mr_block_against_primary);
        assert_eq!(none.primary_min_ker, None);
        assert_eq!(none.primary_cooldown_bars, 0);
        assert_eq!(none.mr_cooldown_bars, 0);
        assert_eq!(h4.mr_cooldown_bars, 0);
        assert!((none.vol_min_mult - 0.35).abs() < 1e-12);
        assert!((none.vol_max_mult - 1.25).abs() < 1e-12);
        assert!((h4.vol_min_mult - 0.35).abs() < 1e-12);
        assert!((h4.vol_max_mult - 1.25).abs() < 1e-12);
        let h4_en = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::H4), true);
        assert!(h4_en.enabled);
        assert_eq!(h4_en.min_hold_bars, 5);
        assert!((h4_en.primary_sl_atr_mult - 1.40).abs() < 1e-12);
        assert!((h4_en.hedge_size_mult - 3.50).abs() < 1e-12);
        assert!((h4_en.hedge_entry_z - 1.28).abs() < 1e-12);
        assert!((h4_en.hedge_sl_atr_mult - 1.40).abs() < 1e-12);
        assert!((h4_en.hedge_tp_atr_mult - 4.2).abs() < 1e-12);
        assert!((h4_en.mr_rsi_low - 31.0).abs() < 1e-12);
        assert!((h4_en.mr_rsi_high - 69.0).abs() < 1e-12);
        assert_eq!(h4_en.primary_tp_atr_mult, None);
        assert_eq!(h4_en.trailing_atr_mult, None);
        assert_eq!(h4_en.trail_activate_atr_mult, None);
        assert_eq!(h4_en.vol_target_pct, Some(0.008));
        assert_eq!(h4_en.max_sl_pct, Some(0.025));
        assert!(h4_en.mr_require_rejection);
        assert!((h4_en.hysteresis_frac - 0.25).abs() < 1e-12);
        assert!((h4_en.mr_exit_z - 0.7).abs() < 1e-12);
        assert_eq!(h4_en.mr_max_ker, Some(0.42));
        assert!(h4_en.mr_block_against_primary);
        assert_eq!(h4_en.primary_min_ker, Some(0.18));
        assert_eq!(h4_en.primary_cooldown_bars, 2);
        assert_eq!(h4_en.mr_cooldown_bars, 0);
        assert_eq!(h4_en.mr_vol_target_pct, Some(0.016));
        assert!((h4_en.vol_min_mult - 0.20).abs() < 1e-12);
        assert!((h4_en.vol_max_mult - 1.60).abs() < 1e-12);
        for cfg in [h4, h4_en, none] {
            assert_eq!(cfg.atr_window, None);
            assert_eq!(cfg.bb_window, None);
            assert_eq!(cfg.rsi_window, None);
            assert_eq!(cfg.ker_window, None);
            assert_eq!(cfg.macro_ema_window, None);
            assert_eq!(cfg.counter_macro_size_mult, None);
            assert!(!cfg.mr_align_macro);
            assert_eq!(cfg.bear_short_th_scale, None);
            assert_eq!(cfg.bear_short_size_mult, None);
            assert_eq!(cfg.bull_long_th_scale, None);
        }
    }
}
