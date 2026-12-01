use crate::models::TreeBoostHedgeConfig;
use crate::types::{PositionSizing, Timeframe};
use super::spec::ModelGroupSpec;

#[derive(Clone)]
pub struct EvolveCandidate {
    pub id: usize,
    pub label: String,
    pub group_idx: usize,
    pub is_baseline: bool,
    pub hedge_cfg: TreeBoostHedgeConfig,
    pub position_sizing: Option<PositionSizing>,
}

impl EvolveCandidate {
    #[allow(clippy::too_many_arguments)]
    fn rg_hedge_config(
        z: f64,
        exit_z: f64,
        rsi_low: f64,
        rsi_high: f64,
        h_sz: f64,
        tp: f64,
        h_sl: f64,
        p_sl: f64,
        m_sl: f64,
        vt: f64,
        pk: f64,
        cd: usize,
        mr_vol_target_pct: Option<f64>,
        vol_min_mult: f64,
        vol_max_mult: f64,
        trail_activate_atr_mult: Option<f64>,
        trailing_atr_mult: Option<f64>,
    ) -> TreeBoostHedgeConfig {
        TreeBoostHedgeConfig {
            enabled: true,
            hedge_size_mult: h_sz,
            hedge_entry_z: z,
            hedge_sl_atr_mult: h_sl,
            hedge_tp_atr_mult: tp,
            primary_sl_atr_mult: p_sl,
            min_hold_bars: 5,
            mr_rsi_low: rsi_low,
            mr_rsi_high: rsi_high,
            primary_tp_atr_mult: None,
            trailing_atr_mult,
            trail_activate_atr_mult,
            vol_target_pct: Some(vt),
            max_sl_pct: Some(m_sl),
            mr_require_rejection: true,
            hysteresis_frac: 0.25,
            mr_exit_z: exit_z,
            mr_max_ker: Some(0.42),
            mr_block_against_primary: true,
            primary_min_ker: Some(pk),
            primary_cooldown_bars: cd,
            mr_cooldown_bars: 0,
            mr_vol_target_pct,
            vol_min_mult,
            vol_max_mult,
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

    fn format_cfg_tag(cfg: &TreeBoostHedgeConfig) -> String {
        let hsl_tag = if (cfg.hedge_sl_atr_mult - 1.4).abs() > 1e-9 {
            if (cfg.hedge_sl_atr_mult * 10.0 - (cfg.hedge_sl_atr_mult * 10.0).round()).abs() > 1e-6
            {
                format!("_HSL{}", (cfg.hedge_sl_atr_mult * 100.0).round() as usize)
            } else {
                format!("_HSL{}", (cfg.hedge_sl_atr_mult * 10.0).round() as usize)
            }
        } else {
            String::new()
        };
        let hy_tag = if (cfg.hysteresis_frac - 0.25).abs() > 1e-9 {
            format!("_HY{}", (cfg.hysteresis_frac * 100.0).round() as usize)
        } else {
            String::new()
        };
        let ta_tag = cfg
            .trail_activate_atr_mult
            .map(|v| format!("_TA{}", (v * 10.0).round() as usize))
            .unwrap_or_default();
        let tr_tag = cfg
            .trailing_atr_mult
            .map(|v| format!("_TR{}", (v * 10.0).round() as usize))
            .unwrap_or_default();
        let ptp_tag = cfg
            .primary_tp_atr_mult
            .map(|v| format!("_PTP{}", (v * 10.0).round() as usize))
            .unwrap_or_default();
        let mvt_tag = cfg
            .mr_vol_target_pct
            .map(|v| format!("_MVT{}", (v * 1000.0).round() as usize))
            .unwrap_or_default();
        let vc_tag = if (cfg.vol_min_mult - 0.35).abs() > 1e-9
            || (cfg.vol_max_mult - 1.25).abs() > 1e-9
        {
            format!(
                "_VC{}_{}",
                (cfg.vol_min_mult * 100.0).round() as usize,
                (cfg.vol_max_mult * 100.0).round() as usize
            )
        } else {
            String::new()
        };
        let win_tag = if cfg.atr_window.is_some()
            || cfg.bb_window.is_some()
            || cfg.rsi_window.is_some()
            || cfg.ker_window.is_some()
        {
            format!(
                "_A{}_B{}_R{}_K{}_MH{}",
                cfg.atr_window.unwrap_or(14),
                cfg.bb_window.unwrap_or(20),
                cfg.rsi_window.unwrap_or(14),
                cfg.ker_window.unwrap_or(20),
                cfg.min_hold_bars
            )
        } else {
            String::new()
        };
        let macro_tag = match (cfg.macro_ema_window, cfg.counter_macro_size_mult) {
            (Some(w), Some(m)) => format!("_ME{}_CM{}", w, (m * 100.0).round() as usize),
            (Some(w), None) => format!("_ME{}", w),
            (None, Some(m)) => format!("_CM{}", (m * 100.0).round() as usize),
            (None, None) => String::new(),
        };
        let mk_tag = cfg
            .mr_max_ker
            .filter(|&k| (k - 0.42).abs() > 1e-9)
            .map(|k| format!("_MK{}", (k * 100.0).round() as usize))
            .unwrap_or_default();
        let mra_tag = if cfg.mr_align_macro { "_MRA" } else { "" };
        let bst_tag = cfg
            .bear_short_th_scale
            .map(|s| format!("_BST{}", (s * 100.0).round() as usize))
            .unwrap_or_default();
        let bss_tag = cfg
            .bear_short_size_mult
            .map(|s| format!("_BSS{}", (s * 100.0).round() as usize))
            .unwrap_or_default();
        format!(
            "Z{}_EZ{}_R{}_SZ{}_TP{}_PSL{}_MSL{}_VT{}_PK{}_CD{}{}{}{}{}{}{}{}{}{}{}{}{}{}",
            (cfg.hedge_entry_z * 100.0).round() as usize,
            (cfg.mr_exit_z * 10.0).round() as usize,
            cfg.mr_rsi_low as usize,
            (cfg.hedge_size_mult * 100.0).round() as usize,
            (cfg.hedge_tp_atr_mult * 10.0).round() as usize,
            (cfg.primary_sl_atr_mult * 100.0).round() as usize,
            (cfg.max_sl_pct.unwrap_or(0.0) * 1000.0).round() as usize,
            (cfg.vol_target_pct.unwrap_or(0.0) * 1000.0).round() as usize,
            (cfg.primary_min_ker.unwrap_or(0.0) * 100.0).round() as usize,
            cfg.primary_cooldown_bars,
            hsl_tag,
            hy_tag,
            ta_tag,
            tr_tag,
            ptp_tag,
            mvt_tag,
            vc_tag,
            win_tag,
            macro_tag,
            mk_tag,
            mra_tag,
            bst_tag,
            bss_tag,
        )
    }

    fn build_h1_candidates(
        base_hedge: TreeBoostHedgeConfig,
        poic10: Option<PositionSizing>,
        _groups: &[ModelGroupSpec],
    ) -> Vec<Self> {
        let mut out = Vec::with_capacity(11);
        out.push(Self {
            id: 0,
            label: "BASELINE_R2_HEDGE".to_string(),
            group_idx: 0,
            is_baseline: true,
            hedge_cfg: base_hedge,
            position_sizing: None,
        });

        let mut push_cand = |label: String, cfg: TreeBoostHedgeConfig| {
            let id = out.len();
            out.push(Self {
                id,
                label,
                group_idx: 0,
                is_baseline: false,
                hedge_cfg: cfg,
                position_sizing: poic10.clone(),
            });
        };

        for &w in &[30usize, 34] {
            let mut cfg = base_hedge;
            cfg.atr_window = Some(w);
            push_cand(format!("H1_ATR{}", w), cfg);
        }

        for &bss in &[4.4_f64, 4.8] {
            let mut cfg = base_hedge;
            cfg.bear_short_size_mult = Some(bss);
            push_cand(format!("H1_BSS{}", (bss * 10.0).round() as usize), cfg);
        }

        for &cm in &[0.03_f64, 0.07] {
            let mut cfg = base_hedge;
            cfg.counter_macro_size_mult = Some(cm);
            push_cand(format!("H1_CM{:02}", (cm * 100.0).round() as usize), cfg);
        }

        for &me in &[345usize, 355] {
            let mut cfg = base_hedge;
            cfg.macro_ema_window = Some(me);
            push_cand(format!("H1_ME{}", me), cfg);
        }

        for &hy in &[0.33_f64, 0.37] {
            let mut cfg = base_hedge;
            cfg.hysteresis_frac = hy;
            push_cand(format!("H1_HY{}", (hy * 100.0).round() as usize), cfg);
        }

        out
    }

    fn build_m15_candidates(
        base_hedge: TreeBoostHedgeConfig,
        poic10: Option<PositionSizing>,
        _groups: &[ModelGroupSpec],
    ) -> Vec<Self> {
        let mut out = Vec::with_capacity(7);

        let mut push_cand = |label: &str,
                             is_baseline: bool,
                             hedge_cfg: TreeBoostHedgeConfig,
                             position_sizing: Option<PositionSizing>| {
            out.push(Self {
                id: out.len(),
                label: label.to_string(),
                group_idx: 0,
                is_baseline,
                hedge_cfg,
                position_sizing,
            });
        };

        push_cand("BASELINE_M15", true, base_hedge, None);

        let var_cfg = |f: fn(&mut TreeBoostHedgeConfig)| {
            let mut cfg = base_hedge;
            f(&mut cfg);
            cfg
        };

        push_cand("M15_CM12", false, var_cfg(|c| c.counter_macro_size_mult = Some(0.12)), poic10.clone());
        push_cand(
            "M15_V25_SZ37",
            false,
            var_cfg(|c| {
                c.vol_max_mult = 0.25;
                c.hedge_size_mult = 3.7;
            }),
            poic10.clone(),
        );
        push_cand("M15_MSL12", false, var_cfg(|c| c.max_sl_pct = Some(0.012)), poic10.clone());
        push_cand(
            "M15_SL34",
            false,
            var_cfg(|c| {
                c.primary_sl_atr_mult = 3.4;
                c.hedge_sl_atr_mult = 3.4;
            }),
            poic10.clone(),
        );
        push_cand("M15_VT19", false, var_cfg(|c| c.vol_target_pct = Some(0.00019)), poic10.clone());
        push_cand("M15_BSS32", false, var_cfg(|c| c.bear_short_size_mult = Some(3.20)), poic10);

        out
    }

    fn build_d1_base_cfg(base_hedge: TreeBoostHedgeConfig) -> TreeBoostHedgeConfig {
        let mut cfg = base_hedge;
        cfg.primary_sl_atr_mult = 1.5;
        cfg.min_hold_bars = 2;
        cfg.primary_cooldown_bars = 1;
        cfg.primary_min_ker = Some(0.25);
        cfg.bear_short_th_scale = Some(0.70);
        cfg.bear_short_size_mult = Some(1.0);
        cfg.vol_target_pct = Some(0.011);
        cfg.max_sl_pct = Some(0.022);
        cfg.trailing_atr_mult = Some(1.6);
        cfg.trail_activate_atr_mult = Some(1.6);
        cfg.primary_tp_atr_mult = None;
        cfg.macro_ema_window = Some(100);
        cfg.counter_macro_size_mult = Some(0.35);
        cfg.mr_vol_target_pct = Some(0.008);
        cfg.hedge_size_mult = 1.20;
        cfg.hedge_entry_z = 1.55;
        cfg.hedge_tp_atr_mult = 2.4;
        cfg.hedge_sl_atr_mult = 1.4;
        cfg.mr_rsi_low = 36.0;
        cfg.mr_rsi_high = 64.0;
        cfg.mr_max_ker = Some(0.45);
        cfg.mr_align_macro = false;
        cfg.mr_block_against_primary = true;
        cfg
    }

    fn format_d1_ext_label(
        group_idx: usize,
        cand_num: usize,
        ps_tag: &str,
        cfg: &TreeBoostHedgeConfig,
    ) -> String {
        format!(
            "D1_G{}_C{:03}_{}_VT{}_MSL{}_TR{}_BST{}_BSS{}_CM{}_Z{}_HTP{}_MVT{}",
            group_idx,
            cand_num,
            ps_tag,
            (cfg.vol_target_pct.unwrap_or(0.0) * 1000.0).round() as usize,
            (cfg.max_sl_pct.unwrap_or(0.0) * 1000.0).round() as usize,
            (cfg.trailing_atr_mult.unwrap_or(0.0) * 10.0).round() as usize,
            (cfg.bear_short_th_scale.unwrap_or(0.0) * 100.0).round() as usize,
            (cfg.bear_short_size_mult.unwrap_or(0.0) * 100.0).round() as usize,
            (cfg.counter_macro_size_mult.unwrap_or(0.0) * 100.0).round() as usize,
            (cfg.hedge_entry_z * 100.0).round() as usize,
            (cfg.hedge_tp_atr_mult * 10.0).round() as usize,
            (cfg.mr_vol_target_pct.unwrap_or(0.0) * 1000.0).round() as usize,
        )
    }

    fn format_d1_bridge_label(
        group_idx: usize,
        cand_num: usize,
        ps_tag: &str,
        cfg: &TreeBoostHedgeConfig,
    ) -> String {
        let ta_val = cfg.trail_activate_atr_mult.unwrap_or(0.0);
        let ta_num = if (ta_val * 10.0 - (ta_val * 10.0).round()).abs() > 1e-6 {
            (ta_val * 100.0).round() as usize
        } else {
            (ta_val * 10.0).round() as usize
        };
        format!(
            "D1_G{}_C{:03}_{}_VT{}_MSL{}_TR{}_TA{}_PK{}_BST{}_BSS{}_CM{}_Z{}_HSL{}_HTP{}_EZ{}_MVT{}",
            group_idx,
            cand_num,
            ps_tag,
            (cfg.vol_target_pct.unwrap_or(0.0) * 10000.0).round() as usize,
            (cfg.max_sl_pct.unwrap_or(0.0) * 1000.0).round() as usize,
            (cfg.trailing_atr_mult.unwrap_or(0.0) * 10.0).round() as usize,
            ta_num,
            (cfg.primary_min_ker.unwrap_or(0.0) * 100.0).round() as usize,
            (cfg.bear_short_th_scale.unwrap_or(0.0) * 100.0).round() as usize,
            (cfg.bear_short_size_mult.unwrap_or(0.0) * 100.0).round() as usize,
            (cfg.counter_macro_size_mult.unwrap_or(0.0) * 100.0).round() as usize,
            (cfg.hedge_entry_z * 100.0).round() as usize,
            (cfg.hedge_sl_atr_mult * 10.0).round() as usize,
            (cfg.hedge_tp_atr_mult * 10.0).round() as usize,
            (cfg.mr_exit_z * 100.0).round() as usize,
            (cfg.mr_vol_target_pct.unwrap_or(0.0) * 1000.0).round() as usize,
        )
    }

    fn build_d1_candidates(
        group_idx: usize,
        start_id: usize,
        base_hedge: TreeBoostHedgeConfig,
        poic10: Option<PositionSizing>,
    ) -> Vec<Self> {
        let mut out = Vec::with_capacity(if group_idx == 0 { 234 } else { 233 });
        if group_idx == 0 {
            out.push(Self {
                id: start_id,
                label: "BASELINE_R2_HEDGE".to_string(),
                group_idx: 0,
                is_baseline: true,
                hedge_cfg: base_hedge,
                position_sizing: poic10.clone(),
            });
        }

        let ps_options: [(&str, Option<PositionSizing>); 7] = [
            ("P10", poic10),
            ("P11", Some(PositionSizing::PercentOfInitialCapital(0.11))),
            (
                "DD11_25",
                Some(PositionSizing::DrawdownGovernedInitialCapital {
                    pct: 0.11,
                    max_dd_pct: 0.25,
                    gamma: 1.2,
                    min_scale: 0.50,
                }),
            ),
            (
                "DD11_28",
                Some(PositionSizing::DrawdownGovernedInitialCapital {
                    pct: 0.11,
                    max_dd_pct: 0.28,
                    gamma: 1.0,
                    min_scale: 0.55,
                }),
            ),
            (
                "DD10_28",
                Some(PositionSizing::DrawdownGovernedInitialCapital {
                    pct: 0.10,
                    max_dd_pct: 0.28,
                    gamma: 1.2,
                    min_scale: 0.55,
                }),
            ),
            (
                "DD12_25",
                Some(PositionSizing::DrawdownGovernedInitialCapital {
                    pct: 0.12,
                    max_dd_pct: 0.25,
                    gamma: 1.2,
                    min_scale: 0.50,
                }),
            ),
            (
                "DD10_25",
                Some(PositionSizing::DrawdownGovernedInitialCapital {
                    pct: 0.10,
                    max_dd_pct: 0.25,
                    gamma: 1.2,
                    min_scale: 0.50,
                }),
            ),
        ];

        #[allow(clippy::type_complexity)]
        let specs: [(
            usize,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
        ); 24] = [
            (0, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.55, 36.0, 64.0, 1.20, 2.4, 1.4, 0.008),
            (1, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.55, 36.0, 64.0, 1.20, 2.4, 1.4, 0.008),
            (2, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.55, 36.0, 64.0, 1.20, 2.4, 1.4, 0.008),
            (3, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.55, 36.0, 64.0, 1.20, 2.4, 1.4, 0.008),
            (4, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.55, 36.0, 64.0, 1.20, 2.4, 1.4, 0.008),
            (0, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.60, 36.0, 64.0, 1.20, 2.4, 1.4, 0.009),
            (0, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.50, 34.0, 66.0, 1.20, 2.4, 1.4, 0.008),
            (0, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.65, 36.0, 64.0, 1.20, 2.6, 1.4, 0.008),
            (0, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.55, 36.0, 64.0, 1.20, 2.5, 1.3, 0.007),
            (0, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.60, 36.0, 64.0, 1.35, 2.4, 1.4, 0.008),
            (2, 0.011, 0.022, 1.6, 1.6, 0.25, 0.70, 1.55, 34.0, 66.0, 1.35, 2.5, 1.3, 0.009),
            (0, 0.012, 0.024, 1.6, 1.6, 0.25, 0.70, 1.55, 36.0, 64.0, 1.20, 2.4, 1.4, 0.008),
            (2, 0.012, 0.022, 1.6, 1.6, 0.25, 0.70, 1.60, 36.0, 64.0, 1.20, 2.4, 1.4, 0.009),
            (3, 0.011, 0.024, 1.6, 1.6, 0.25, 0.70, 1.55, 36.0, 64.0, 1.35, 2.6, 1.4, 0.008),
            (0, 0.011, 0.022, 1.5, 1.6, 0.24, 0.70, 1.55, 36.0, 64.0, 1.20, 2.4, 1.4, 0.008),
            (0, 0.011, 0.022, 1.6, 1.7, 0.26, 0.70, 1.55, 36.0, 64.0, 1.20, 2.4, 1.4, 0.008),
            (1, 0.011, 0.022, 1.7, 1.6, 0.25, 0.65, 1.55, 36.0, 64.0, 1.20, 2.4, 1.4, 0.008),
            (1, 0.011, 0.022, 1.6, 1.6, 0.25, 0.75, 1.60, 36.0, 64.0, 1.20, 2.6, 1.4, 0.008),
            (2, 0.011, 0.022, 1.6, 1.7, 0.24, 0.65, 1.50, 34.0, 66.0, 1.20, 2.5, 1.3, 0.007),
            (3, 0.012, 0.024, 1.5, 1.6, 0.26, 0.75, 1.60, 36.0, 64.0, 1.35, 2.4, 1.4, 0.009),
            (4, 0.012, 0.022, 1.7, 1.6, 0.25, 0.70, 1.65, 36.0, 64.0, 1.20, 2.6, 1.4, 0.009),
            (4, 0.011, 0.024, 1.6, 1.6, 0.25, 0.70, 1.55, 34.0, 66.0, 1.35, 2.5, 1.3, 0.007),
            (1, 0.012, 0.022, 1.6, 1.7, 0.26, 0.65, 1.65, 34.0, 66.0, 1.35, 2.4, 1.4, 0.008),
            (2, 0.012, 0.024, 1.6, 1.7, 0.24, 0.75, 1.60, 36.0, 64.0, 1.35, 2.6, 1.4, 0.009),
        ];

        for (
            idx,
            &(
                ps_idx,
                vt,
                msl,
                trail_mult,
                trail_act,
                pk,
                bst,
                entry_z,
                rsi_low,
                rsi_high,
                h_sz,
                h_tp,
                h_sl,
                mr_vt,
            ),
        ) in specs.iter().enumerate()
        {
            let mut cfg = Self::build_d1_base_cfg(base_hedge);
            cfg.primary_min_ker = Some(pk);
            cfg.bear_short_th_scale = Some(bst);
            cfg.vol_target_pct = Some(vt);
            cfg.max_sl_pct = Some(msl);
            cfg.trailing_atr_mult = Some(trail_mult);
            cfg.trail_activate_atr_mult = Some(trail_act);
            cfg.mr_vol_target_pct = Some(mr_vt);
            cfg.hedge_size_mult = h_sz;
            cfg.hedge_entry_z = entry_z;
            cfg.hedge_tp_atr_mult = h_tp;
            cfg.hedge_sl_atr_mult = h_sl;
            cfg.mr_rsi_low = rsi_low;
            cfg.mr_rsi_high = rsi_high;

            let (ps_tag, ref ps_val) = ps_options[ps_idx];
            let id = start_id + out.len();
            let label = format!(
                "D1_G{}_C{:02}_{}_VT{}_MSL{}_TR{}_TA{}_PK{}_BST{}_BSS10_MK45_Z{}_R{}_HS{}_HTP{}_HSL{}_MVT{}_B1",
                group_idx,
                idx + 1,
                ps_tag,
                (vt * 1000.0).round() as usize,
                (msl * 1000.0).round() as usize,
                (trail_mult * 10.0).round() as usize,
                (trail_act * 10.0).round() as usize,
                (pk * 100.0).round() as usize,
                (bst * 100.0).round() as usize,
                (entry_z * 100.0).round() as usize,
                rsi_low as usize,
                (h_sz * 100.0).round() as usize,
                (h_tp * 10.0).round() as usize,
                (h_sl * 10.0).round() as usize,
                (mr_vt * 1000.0).round() as usize,
            );
            out.push(Self {
                id,
                label,
                group_idx,
                is_baseline: false,
                hedge_cfg: cfg,
                position_sizing: ps_val.clone(),
            });
        }

        let mut ext_num = specs.len() + 1;
        let push_ext = |out: &mut Vec<Self>,
                        ext_num: &mut usize,
                        cfg: TreeBoostHedgeConfig,
                        ps_tag: &str,
                        ps_val: Option<PositionSizing>| {
            if out
                .iter()
                .any(|c| !c.is_baseline && c.hedge_cfg == cfg && c.position_sizing == ps_val)
            {
                return;
            }
            let id = start_id + out.len();
            let label = Self::format_d1_ext_label(group_idx, *ext_num, ps_tag, &cfg);
            *ext_num += 1;
            out.push(Self {
                id,
                label,
                group_idx,
                is_baseline: false,
                hedge_cfg: cfg,
                position_sizing: ps_val,
            });
        };

        let dd_indices = [4usize, 2, 3, 5];

        for &ps_idx in &dd_indices {
            let (ps_tag, ref ps_val) = ps_options[ps_idx];
            for &bst in &[0.60_f64, 0.65, 0.70] {
                for &bss in &[1.0_f64, 1.15, 1.25] {
                    let mut cfg = Self::build_d1_base_cfg(base_hedge);
                    cfg.bear_short_th_scale = Some(bst);
                    cfg.bear_short_size_mult = Some(bss);
                    push_ext(&mut out, &mut ext_num, cfg, ps_tag, ps_val.clone());
                }
            }
            for &(bst, bss) in &[(0.60_f64, 1.15), (0.65, 1.15), (0.65, 1.25), (0.70, 1.25)] {
                let mut cfg = Self::build_d1_base_cfg(base_hedge);
                cfg.bear_short_th_scale = Some(bst);
                cfg.bear_short_size_mult = Some(bss);
                cfg.counter_macro_size_mult = Some(0.45);
                push_ext(&mut out, &mut ext_num, cfg, ps_tag, ps_val.clone());
            }
        }

        for &ps_idx in &dd_indices {
            let (ps_tag, ref ps_val) = ps_options[ps_idx];
            for &tr in &[1.6_f64, 1.7, 1.8] {
                for &(vt, msl) in &[(0.011_f64, 0.022_f64), (0.012, 0.023)] {
                    let mut cfg = Self::build_d1_base_cfg(base_hedge);
                    cfg.trailing_atr_mult = Some(tr);
                    cfg.vol_target_pct = Some(vt);
                    cfg.max_sl_pct = Some(msl);
                    cfg.bear_short_th_scale = Some(0.65);
                    cfg.bear_short_size_mult = Some(1.15);
                    push_ext(&mut out, &mut ext_num, cfg, ps_tag, ps_val.clone());
                }
            }
            for &(vt, msl) in &[(0.011_f64, 0.023_f64), (0.012, 0.022)] {
                for &cm in &[0.35_f64, 0.45] {
                    let mut cfg = Self::build_d1_base_cfg(base_hedge);
                    cfg.trailing_atr_mult = Some(1.7);
                    cfg.vol_target_pct = Some(vt);
                    cfg.max_sl_pct = Some(msl);
                    cfg.counter_macro_size_mult = Some(cm);
                    cfg.bear_short_th_scale = Some(0.65);
                    cfg.bear_short_size_mult = Some(1.15);
                    push_ext(&mut out, &mut ext_num, cfg, ps_tag, ps_val.clone());
                }
            }
            for &tr in &[1.7_f64, 1.8] {
                for &cm in &[0.35_f64, 0.45] {
                    let mut cfg = Self::build_d1_base_cfg(base_hedge);
                    cfg.trailing_atr_mult = Some(tr);
                    cfg.vol_target_pct = Some(0.012);
                    cfg.max_sl_pct = Some(0.023);
                    cfg.counter_macro_size_mult = Some(cm);
                    cfg.bear_short_th_scale = Some(0.60);
                    cfg.bear_short_size_mult = Some(1.25);
                    push_ext(&mut out, &mut ext_num, cfg, ps_tag, ps_val.clone());
                }
            }
        }

        for &ps_idx in &dd_indices {
            let (ps_tag, ref ps_val) = ps_options[ps_idx];
            for &z in &[1.50_f64, 1.55, 1.60] {
                for &htp in &[2.4_f64, 2.5] {
                    for &mvt in &[0.008_f64, 0.009] {
                        let mut cfg = Self::build_d1_base_cfg(base_hedge);
                        cfg.hedge_entry_z = z;
                        cfg.hedge_tp_atr_mult = htp;
                        cfg.mr_vol_target_pct = Some(mvt);
                        cfg.bear_short_th_scale = Some(0.65);
                        cfg.bear_short_size_mult = Some(1.15);
                        cfg.trailing_atr_mult = Some(1.7);
                        push_ext(&mut out, &mut ext_num, cfg, ps_tag, ps_val.clone());
                    }
                }
            }
            for &(bst, bss, tr, msl) in &[(0.60_f64, 1.15, 1.7, 0.022), (0.65, 1.25, 1.8, 0.023)] {
                for &(z, htp, mvt) in &[(1.50_f64, 2.5, 0.009), (1.55, 2.4, 0.009)] {
                    let mut cfg = Self::build_d1_base_cfg(base_hedge);
                    cfg.bear_short_th_scale = Some(bst);
                    cfg.bear_short_size_mult = Some(bss);
                    cfg.trailing_atr_mult = Some(tr);
                    cfg.vol_target_pct = Some(0.012);
                    cfg.max_sl_pct = Some(msl);
                    cfg.counter_macro_size_mult = Some(0.45);
                    cfg.hedge_entry_z = z;
                    cfg.hedge_tp_atr_mult = htp;
                    cfg.mr_vol_target_pct = Some(mvt);
                    push_ext(&mut out, &mut ext_num, cfg, ps_tag, ps_val.clone());
                }
            }
        }

        let focused_specs: [(usize, f64, f64, f64, f64, f64, f64, f64, f64, f64); 12] = [
            (4, 0.012, 0.022, 1.6, 0.55, 1.15, 0.45, 1.50, 2.4, 0.008),
            (4, 0.012, 0.023, 1.7, 0.55, 1.30, 0.45, 1.55, 2.5, 0.009),
            (4, 0.012, 0.022, 1.7, 0.60, 1.30, 0.55, 1.50, 2.5, 0.008),
            (4, 0.013, 0.022, 1.6, 0.60, 1.15, 0.45, 1.55, 2.4, 0.009),
            (4, 0.013, 0.023, 1.7, 0.55, 1.15, 0.55, 1.50, 2.4, 0.009),
            (4, 0.013, 0.023, 1.6, 0.60, 1.30, 0.55, 1.55, 2.5, 0.008),
            (3, 0.012, 0.022, 1.6, 0.55, 1.15, 0.45, 1.50, 2.4, 0.008),
            (3, 0.012, 0.023, 1.7, 0.55, 1.30, 0.45, 1.55, 2.5, 0.009),
            (3, 0.012, 0.022, 1.7, 0.60, 1.30, 0.55, 1.50, 2.5, 0.008),
            (3, 0.013, 0.022, 1.6, 0.60, 1.15, 0.45, 1.55, 2.4, 0.009),
            (3, 0.013, 0.023, 1.7, 0.55, 1.15, 0.55, 1.50, 2.4, 0.009),
            (3, 0.013, 0.023, 1.6, 0.60, 1.30, 0.55, 1.55, 2.5, 0.008),
        ];

        for &(ps_idx, vt, msl, tr, bst, bss, cm, z, htp, mvt) in &focused_specs {
            let (ps_tag, ref ps_val) = ps_options[ps_idx];
            let mut cfg = Self::build_d1_base_cfg(base_hedge);
            cfg.vol_target_pct = Some(vt);
            cfg.max_sl_pct = Some(msl);
            cfg.trailing_atr_mult = Some(tr);
            cfg.bear_short_th_scale = Some(bst);
            cfg.bear_short_size_mult = Some(bss);
            cfg.counter_macro_size_mult = Some(cm);
            cfg.hedge_entry_z = z;
            cfg.hedge_tp_atr_mult = htp;
            cfg.mr_vol_target_pct = Some(mvt);
            push_ext(&mut out, &mut ext_num, cfg, ps_tag, ps_val.clone());
        }

        #[allow(clippy::type_complexity)]
        let bridge_specs: [(
            usize,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
        ); 16] = [
            (6, 0.0115, 0.022, 1.6, 1.6, 0.25, 0.55, 1.15, 0.45, 1.50, 1.2, 2.1, 0.0, 0.008),
            (6, 0.0115, 0.022, 1.6, 1.7, 0.26, 0.60, 1.25, 0.50, 1.55, 1.3, 2.4, 0.20, 0.009),
            (6, 0.012, 0.023, 1.7, 1.6, 0.25, 0.60, 1.15, 0.50, 1.55, 1.4, 2.1, 0.0, 0.009),
            (6, 0.012, 0.023, 1.7, 1.7, 0.26, 0.55, 1.25, 0.45, 1.50, 1.2, 2.4, 0.20, 0.008),
            (6, 0.0125, 0.022, 1.7, 1.6, 0.26, 0.55, 1.25, 0.50, 1.50, 1.3, 2.1, 0.20, 0.009),
            (6, 0.0125, 0.022, 1.7, 1.7, 0.25, 0.60, 1.15, 0.45, 1.55, 1.4, 2.4, 0.0, 0.008),
            (6, 0.012, 0.023, 1.6, 1.6, 0.26, 0.60, 1.25, 0.45, 1.55, 1.3, 2.1, 0.20, 0.008),
            (6, 0.0125, 0.023, 1.6, 1.7, 0.25, 0.55, 1.15, 0.50, 1.50, 1.4, 2.4, 0.0, 0.009),
            (4, 0.0115, 0.023, 1.6, 1.6, 0.26, 0.60, 1.15, 0.50, 1.50, 1.4, 2.4, 0.20, 0.008),
            (4, 0.0115, 0.023, 1.6, 1.7, 0.25, 0.55, 1.25, 0.45, 1.55, 1.2, 2.1, 0.0, 0.009),
            (4, 0.012, 0.022, 1.7, 1.6, 0.26, 0.55, 1.15, 0.45, 1.55, 1.3, 2.4, 0.20, 0.009),
            (4, 0.012, 0.022, 1.7, 1.7, 0.25, 0.60, 1.25, 0.50, 1.50, 1.4, 2.1, 0.0, 0.008),
            (4, 0.0125, 0.023, 1.7, 1.6, 0.25, 0.60, 1.25, 0.45, 1.50, 1.2, 2.4, 0.0, 0.009),
            (4, 0.0125, 0.023, 1.7, 1.7, 0.26, 0.55, 1.15, 0.50, 1.55, 1.3, 2.1, 0.20, 0.008),
            (4, 0.0115, 0.022, 1.6, 1.7, 0.26, 0.55, 1.25, 0.50, 1.55, 1.3, 2.1, 0.0, 0.009),
            (4, 0.012, 0.022, 1.6, 1.6, 0.25, 0.60, 1.15, 0.45, 1.50, 1.2, 2.4, 0.20, 0.008),
        ];

        #[allow(clippy::type_complexity)]
        let fine_specs: [(
            usize,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
        ); 12] = [
            (4, 0.0115, 0.022, 1.6, 1.65, 0.25, 0.55, 1.25, 0.50, 1.55, 1.3, 2.0, 0.0, 0.008),
            (4, 0.0115, 0.022, 1.6, 1.70, 0.26, 0.55, 1.25, 0.50, 1.55, 1.3, 2.2, 0.0, 0.009),
            (4, 0.0115, 0.023, 1.7, 1.65, 0.26, 0.50, 1.35, 0.55, 1.55, 1.4, 2.0, 0.0, 0.009),
            (4, 0.0120, 0.022, 1.6, 1.70, 0.25, 0.50, 1.35, 0.55, 1.60, 1.3, 2.2, 0.0, 0.008),
            (4, 0.0120, 0.023, 1.7, 1.65, 0.25, 0.55, 1.25, 0.55, 1.60, 1.4, 2.2, 0.0, 0.009),
            (4, 0.0120, 0.023, 1.7, 1.70, 0.26, 0.50, 1.35, 0.50, 1.60, 1.4, 2.0, 0.0, 0.008),
            (3, 0.0115, 0.022, 1.6, 1.65, 0.26, 0.50, 1.25, 0.55, 1.55, 1.3, 2.0, 0.0, 0.009),
            (3, 0.0115, 0.022, 1.7, 1.70, 0.25, 0.55, 1.35, 0.50, 1.60, 1.4, 2.2, 0.0, 0.008),
            (3, 0.0115, 0.023, 1.6, 1.70, 0.26, 0.55, 1.35, 0.55, 1.55, 1.4, 2.2, 0.0, 0.008),
            (3, 0.0120, 0.022, 1.7, 1.65, 0.25, 0.50, 1.35, 0.50, 1.55, 1.4, 2.0, 0.0, 0.009),
            (3, 0.0120, 0.023, 1.6, 1.65, 0.26, 0.55, 1.25, 0.55, 1.60, 1.3, 2.2, 0.0, 0.008),
            (3, 0.0120, 0.023, 1.7, 1.70, 0.25, 0.50, 1.25, 0.50, 1.60, 1.3, 2.0, 0.0, 0.009),
        ];

        #[allow(clippy::type_complexity)]
        let micro_specs: [(
            usize,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
        ); 8] = [
            (6, 0.0125, 0.023, 1.6, 1.65, 0.25, 0.55, 1.15, 0.55, 1.50, 1.4, 2.4, 0.0, 0.009),
            (6, 0.0125, 0.022, 1.6, 1.70, 0.25, 0.55, 1.20, 0.50, 1.50, 1.4, 2.4, 0.0, 0.009),
            (6, 0.0130, 0.023, 1.7, 1.65, 0.25, 0.55, 1.15, 0.50, 1.50, 1.4, 2.4, 0.0, 0.009),
            (6, 0.0120, 0.022, 1.7, 1.70, 0.25, 0.55, 1.20, 0.55, 1.50, 1.4, 2.4, 0.0, 0.009),
            (4, 0.0130, 0.023, 1.7, 1.65, 0.25, 0.55, 1.15, 0.55, 1.50, 1.4, 2.4, 0.0, 0.009),
            (4, 0.0130, 0.022, 1.7, 1.70, 0.25, 0.55, 1.20, 0.55, 1.50, 1.4, 2.4, 0.0, 0.009),
            (4, 0.0125, 0.023, 1.6, 1.70, 0.25, 0.55, 1.15, 0.50, 1.50, 1.4, 2.4, 0.0, 0.009),
            (4, 0.0120, 0.022, 1.6, 1.65, 0.25, 0.55, 1.20, 0.50, 1.50, 1.4, 2.4, 0.0, 0.009),
        ];

        for &(ps_idx, vt, msl, tr, ta, pk, bst, bss, cm, z, hsl, htp, ez, mvt) in bridge_specs
            .iter()
            .chain(fine_specs.iter())
            .chain(micro_specs.iter())
        {
            let (ps_tag, ref ps_val) = ps_options[ps_idx];
            let mut cfg = Self::build_d1_base_cfg(base_hedge);
            cfg.vol_target_pct = Some(vt);
            cfg.max_sl_pct = Some(msl);
            cfg.trailing_atr_mult = Some(tr);
            cfg.trail_activate_atr_mult = Some(ta);
            cfg.primary_min_ker = Some(pk);
            cfg.bear_short_th_scale = Some(bst);
            cfg.bear_short_size_mult = Some(bss);
            cfg.counter_macro_size_mult = Some(cm);
            cfg.hedge_entry_z = z;
            cfg.hedge_sl_atr_mult = hsl;
            cfg.hedge_tp_atr_mult = htp;
            cfg.mr_exit_z = ez;
            cfg.mr_vol_target_pct = Some(mvt);
            if out
                .iter()
                .any(|c| !c.is_baseline && c.hedge_cfg == cfg && c.position_sizing == *ps_val)
            {
                continue;
            }
            let id = start_id + out.len();
            let label = Self::format_d1_bridge_label(group_idx, ext_num, ps_tag, &cfg);
            ext_num += 1;
            out.push(Self {
                id,
                label,
                group_idx,
                is_baseline: false,
                hedge_cfg: cfg,
                position_sizing: ps_val.clone(),
            });
        }

        out
    }

    fn build_h4_candidates(
        base_hedge: TreeBoostHedgeConfig,
        poic10: Option<PositionSizing>,
        _groups: &[ModelGroupSpec],
    ) -> Vec<Self> {
        let poic08 = Some(PositionSizing::PercentOfInitialCapital(0.08));
        let mut out = Vec::with_capacity(7);

        let mut push_cand = |label: &str,
                             is_baseline: bool,
                             hedge_cfg: TreeBoostHedgeConfig,
                             position_sizing: Option<PositionSizing>| {
            out.push(Self {
                id: out.len(),
                label: label.to_string(),
                group_idx: 0,
                is_baseline,
                hedge_cfg,
                position_sizing,
            });
        };

        let var_cfg = |f: fn(&mut TreeBoostHedgeConfig)| {
            let mut cfg = base_hedge;
            f(&mut cfg);
            cfg
        };

        push_cand("BASELINE_H4", true, base_hedge, None);
        push_cand("H4_MVT14", false, var_cfg(|c| c.mr_vol_target_pct = Some(0.014)), poic10.clone());
        push_cand("H4_MVT18", false, var_cfg(|c| c.mr_vol_target_pct = Some(0.018)), poic10.clone());
        push_cand("H4_VT07", false, var_cfg(|c| c.vol_target_pct = Some(0.007)), poic10.clone());
        push_cand("H4_VT09", false, var_cfg(|c| c.vol_target_pct = Some(0.009)), poic10.clone());
        push_cand(
            "H4_TR640",
            false,
            var_cfg(|c| {
                c.trailing_atr_mult = Some(6.0);
                c.trail_activate_atr_mult = Some(4.0);
            }),
            poic10,
        );
        push_cand("H4_POIC08", false, base_hedge, poic08);

        out
    }

    pub fn build_candidates(tf: Timeframe, groups: &[ModelGroupSpec]) -> Vec<Self> {
        let poic10 = Some(PositionSizing::PercentOfInitialCapital(0.10));

        match tf {
            Timeframe::H4 => {
                let base_hedge = TreeBoostHedgeConfig::for_timeframe(Some(tf), true);
                return Self::build_h4_candidates(base_hedge, poic10, groups);
            }
            Timeframe::H1 => {
                let base_hedge = TreeBoostHedgeConfig::for_timeframe(Some(tf), true);
                return Self::build_h1_candidates(base_hedge, poic10, groups);
            }
            Timeframe::M15 => {
                let base_hedge = TreeBoostHedgeConfig::for_timeframe(Some(tf), true);
                return Self::build_m15_candidates(base_hedge, poic10, groups);
            }
            Timeframe::D1 => {
                let base_hedge = TreeBoostHedgeConfig::for_timeframe(Some(tf), true);
                let mut out = Vec::with_capacity(groups.len() * 233 + 1);
                for group_idx in 0..groups.len() {
                    out.extend(Self::build_d1_candidates(
                        group_idx,
                        out.len(),
                        base_hedge,
                        poic10.clone(),
                    ));
                }
                return out;
            }
            _ => {}
        }

        let mut base_hedge = TreeBoostHedgeConfig::for_timeframe(Some(tf), true);
        base_hedge.mr_vol_target_pct = None;
        base_hedge.vol_min_mult = 0.35;
        base_hedge.vol_max_mult = 1.25;
        base_hedge.trail_activate_atr_mult = None;

        let mut out = Vec::with_capacity(groups.len() * 140 + 1);
        let mut id = 0usize;

        let anchors: [(&str, f64, f64, f64, f64, f64, f64, f64, f64, f64, f64, Option<f64>); 4] = [
            ("ANC_C110", 1.25, 0.8, 31.0, 69.0, 3.25, 4.0, 1.40, 0.18, 0.20, 1.60, Some(0.024)),
            ("ANC_C116", 1.30, 0.7, 30.0, 70.0, 3.25, 4.0, 1.40, 0.18, 0.20, 1.60, Some(0.020)),
            ("ANC_C118", 1.30, 0.7, 30.0, 70.0, 3.25, 4.0, 1.40, 0.18, 0.20, 1.60, Some(0.024)),
            ("ANC_C046", 1.25, 0.8, 31.0, 69.0, 3.00, 3.6, 1.40, 0.18, 0.20, 1.60, Some(0.024)),
        ];

        let trail_pairs: [(Option<f64>, Option<f64>); 6] = [
            (None, None),
            (Some(4.0), Some(3.0)),
            (Some(5.0), Some(3.5)),
            (Some(6.0), Some(4.0)),
            (Some(8.0), Some(4.5)),
            (Some(10.0), Some(5.0)),
        ];

        let trail_bases: [(f64, f64, f64, f64, f64, f64, f64, Option<f64>, f64, f64); 4] = [
            (1.30, 0.7, 30.0, 70.0, 3.25, 4.0, 0.18, Some(0.020), 0.20, 1.60),
            (1.30, 0.7, 30.0, 70.0, 3.25, 4.0, 0.18, Some(0.024), 0.20, 1.60),
            (1.25, 0.8, 31.0, 69.0, 3.25, 4.0, 0.18, Some(0.024), 0.20, 1.60),
            (1.30, 0.7, 30.0, 70.0, 3.25, 4.0, 0.20, Some(0.020), 0.22, 1.35),
        ];

        let mr_profiles: [(f64, f64, f64, f64); 3] = [
            (1.30, 0.7, 30.0, 70.0),
            (1.28, 0.7, 31.0, 69.0),
            (1.25, 0.8, 31.0, 69.0),
        ];

        for group_idx in 0..groups.len() {
            if group_idx == 0 {
                out.push(Self {
                    id,
                    label: "BASELINE_R2_HEDGE".to_string(),
                    group_idx,
                    is_baseline: true,
                    hedge_cfg: base_hedge,
                    position_sizing: None,
                });
                id += 1;
            }

            let mut seen_cfgs: Vec<TreeBoostHedgeConfig> = Vec::with_capacity(140);

            for &(tag, z, exit_z, r_low, r_high, h_sz, tp, h_sl, pk, vol_min, vol_max, mr_vt) in
                &anchors
            {
                let cfg = Self::rg_hedge_config(
                    z, exit_z, r_low, r_high, h_sz, tp, h_sl, 1.40, 0.025, 0.012, pk, 2, mr_vt,
                    vol_min, vol_max, None, None,
                );
                seen_cfgs.push(cfg);
                out.push(Self {
                    id,
                    label: format!("C{:03}_{}_{}", id, tag, Self::format_cfg_tag(&cfg)),
                    group_idx,
                    is_baseline: false,
                    hedge_cfg: cfg,
                    position_sizing: poic10.clone(),
                });
                id += 1;
            }

            let mut push_grid_cfg = |prefix: &str, cfg: TreeBoostHedgeConfig| {
                if seen_cfgs.contains(&cfg) {
                    return;
                }
                seen_cfgs.push(cfg);
                out.push(Self {
                    id,
                    label: format!("C{:03}_{}_{}", id, prefix, Self::format_cfg_tag(&cfg)),
                    group_idx,
                    is_baseline: false,
                    hedge_cfg: cfg,
                    position_sizing: poic10.clone(),
                });
                id += 1;
            };

            for &(z, exit_z, r_low, r_high, h_sz, tp, pk, mr_vt, vol_min, vol_max) in &trail_bases
            {
                for &(trail_act, trail_mult) in &trail_pairs {
                    let cfg = Self::rg_hedge_config(
                        z, exit_z, r_low, r_high, h_sz, tp, 1.40, 1.40, 0.025, 0.012, pk, 2,
                        mr_vt, vol_min, vol_max, trail_act, trail_mult,
                    );
                    push_grid_cfg("GA", cfg);
                }
            }

            for &(trail_act, trail_mult) in &[(None, None), (Some(6.0), Some(4.0))] {
                for &(z, exit_z, r_low, r_high) in &mr_profiles {
                    for &h_sz in &[3.25_f64, 3.50] {
                        for &mr_vt in &[Some(0.022_f64), Some(0.026)] {
                            for &tp in &[3.8_f64, 4.2] {
                                for &pk in &[0.18_f64, 0.19] {
                                    let cfg = Self::rg_hedge_config(
                                        z, exit_z, r_low, r_high, h_sz, tp, 1.40, 1.40, 0.025,
                                        0.012, pk, 2, mr_vt, 0.20, 1.60, trail_act, trail_mult,
                                    );
                                    push_grid_cfg("GB", cfg);
                                }
                            }
                        }
                    }
                }
            }

            for &(z, exit_z, r_low, r_high, h_sz, tp, pk, mr_vt, _, _) in &trail_bases[..3] {
                for &(trail_act, trail_mult) in &trail_pairs {
                    let cfg = Self::rg_hedge_config(
                        z, exit_z, r_low, r_high, h_sz, tp, 1.40, 1.40, 0.025, 0.012, pk, 2,
                        mr_vt, 0.22, 1.35, trail_act, trail_mult,
                    );
                    push_grid_cfg("GC", cfg);
                }
            }
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_candidates_h4_grid() {
        let groups = ModelGroupSpec::build_model_groups(Timeframe::H4);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].label, "H4_M0_BASE");

        let cands = EvolveCandidate::build_candidates(Timeframe::H4, &groups);
        assert_eq!(cands.len(), 7);
        assert_eq!(cands.iter().filter(|c| c.is_baseline).count(), 1);
        assert!(cands[0].is_baseline);
        assert_eq!(cands[0].label, "BASELINE_H4");
        assert!(cands[0].position_sizing.is_none());

        let base_cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::H4), true);
        let poic10 = Some(PositionSizing::PercentOfInitialCapital(0.10));
        let poic08 = Some(PositionSizing::PercentOfInitialCapital(0.08));
        let expected_labels = [
            "BASELINE_H4",
            "H4_MVT14",
            "H4_MVT18",
            "H4_VT07",
            "H4_VT09",
            "H4_TR640",
            "H4_POIC08",
        ];
        for (idx, (c, exp_label)) in cands.iter().zip(expected_labels.iter()).enumerate() {
            assert_eq!(c.id, idx);
            assert_eq!(c.group_idx, 0);
            assert_eq!(c.label, *exp_label);
            assert_eq!(c.is_baseline, idx == 0);
            match idx {
                0 => assert!(c.position_sizing.is_none()),
                6 => assert_eq!(c.position_sizing, poic08),
                _ => assert_eq!(c.position_sizing, poic10),
            }
        }

        assert_eq!(cands[0].hedge_cfg, base_cfg);
        assert_eq!(cands[1].hedge_cfg.mr_vol_target_pct, Some(0.014));
        assert_eq!(cands[2].hedge_cfg.mr_vol_target_pct, Some(0.018));
        assert_eq!(cands[3].hedge_cfg.vol_target_pct, Some(0.007));
        assert_eq!(cands[4].hedge_cfg.vol_target_pct, Some(0.009));
        assert_eq!(cands[5].hedge_cfg.trailing_atr_mult, Some(6.0));
        assert_eq!(cands[5].hedge_cfg.trail_activate_atr_mult, Some(4.0));
        assert_eq!(cands[6].hedge_cfg, base_cfg);
    }

    #[test]
    fn test_build_candidates_iteration_23_grid() {
        let groups = ModelGroupSpec::build_model_groups(Timeframe::H6);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].label, "M0_BASE");
        assert_eq!(groups[0].model_cfg.horizon, 12);
        assert_eq!(groups[0].model_cfg.num_trees, 35);
        assert_eq!(groups[0].model_cfg.max_depth, 2);
        assert!((groups[0].model_cfg.learning_rate - 0.020).abs() < 1e-6);
        assert!((groups[0].model_cfg.l2_regularization - 0.16).abs() < 1e-6);
        assert!(groups[0].secondary_model_cfg.is_none());
        assert!((groups[0].primary_weight - 1.0).abs() < 1e-12);

        let cands = EvolveCandidate::build_candidates(Timeframe::H6, &groups);
        assert_eq!(cands.len(), 140);
        assert_eq!(cands.iter().filter(|c| c.is_baseline).count(), 1);
        assert_eq!(cands.iter().filter(|c| c.group_idx == 0).count(), 140);

        let base = cands.iter().find(|c| c.is_baseline).unwrap();
        assert_eq!(base.hedge_cfg.mr_vol_target_pct, None);
        assert_eq!(base.hedge_cfg.trail_activate_atr_mult, None);
        assert_eq!(base.hedge_cfg.trailing_atr_mult, None);
        assert!((base.hedge_cfg.vol_min_mult - 0.35).abs() < 1e-12);
        assert!((base.hedge_cfg.vol_max_mult - 1.25).abs() < 1e-12);

        for tag in ["ANC_C110", "ANC_C116", "ANC_C118", "ANC_C046"] {
            let matches: Vec<&EvolveCandidate> =
                cands.iter().filter(|c| c.label.contains(tag)).collect();
            assert_eq!(matches.len(), 1);
            assert_eq!(matches[0].hedge_cfg.trail_activate_atr_mult, None);
            assert_eq!(matches[0].hedge_cfg.trailing_atr_mult, None);
        }

        let anc_c116 = cands
            .iter()
            .find(|c| c.label.contains("ANC_C116"))
            .unwrap();
        assert!((anc_c116.hedge_cfg.hedge_entry_z - 1.30).abs() < 1e-12);
        assert!((anc_c116.hedge_cfg.mr_exit_z - 0.7).abs() < 1e-12);
        assert!((anc_c116.hedge_cfg.mr_rsi_low - 30.0).abs() < 1e-12);
        assert!((anc_c116.hedge_cfg.hedge_size_mult - 3.25).abs() < 1e-12);
        assert!((anc_c116.hedge_cfg.hedge_tp_atr_mult - 4.0).abs() < 1e-12);
        assert_eq!(anc_c116.hedge_cfg.primary_min_ker, Some(0.18));
        assert_eq!(anc_c116.hedge_cfg.mr_vol_target_pct, Some(0.020));
        assert!((anc_c116.hedge_cfg.vol_min_mult - 0.20).abs() < 1e-12);
        assert!((anc_c116.hedge_cfg.vol_max_mult - 1.60).abs() < 1e-12);

        let non_base: Vec<&EvolveCandidate> = cands.iter().filter(|c| !c.is_baseline).collect();
        for (i, a) in non_base.iter().enumerate() {
            for b in non_base.iter().skip(i + 1) {
                assert_ne!(a.hedge_cfg, b.hedge_cfg);
                assert_ne!(a.label, b.label);
            }
        }

        for &(ta, tr) in &[
            (None, None),
            (Some(4.0), Some(3.0)),
            (Some(5.0), Some(3.5)),
            (Some(6.0), Some(4.0)),
            (Some(8.0), Some(4.5)),
            (Some(10.0), Some(5.0)),
        ] {
            assert_eq!(
                non_base
                    .iter()
                    .filter(|c| c.hedge_cfg.trail_activate_atr_mult == ta
                        && c.hedge_cfg.trailing_atr_mult == tr
                        && (c.hedge_cfg.hedge_tp_atr_mult - 4.0).abs() < 1e-12
                        && (c.hedge_cfg.hedge_size_mult - 3.25).abs() < 1e-12)
                    .count(),
                7
            );
        }

        for &(z, ez, rl, rh) in &[
            (1.30, 0.7, 30.0, 70.0),
            (1.28, 0.7, 31.0, 69.0),
            (1.25, 0.8, 31.0, 69.0),
        ] {
            for &sz in &[3.25, 3.50] {
                for &mvt in &[0.022, 0.026] {
                    for &tp in &[3.8, 4.2] {
                        for &pk in &[0.18, 0.19] {
                            assert!(non_base.iter().any(|c| {
                                (c.hedge_cfg.hedge_entry_z - z).abs() < 1e-12
                                    && (c.hedge_cfg.mr_exit_z - ez).abs() < 1e-12
                                    && (c.hedge_cfg.mr_rsi_low - rl).abs() < 1e-12
                                    && (c.hedge_cfg.mr_rsi_high - rh).abs() < 1e-12
                                    && (c.hedge_cfg.hedge_size_mult - sz).abs() < 1e-12
                                    && c.hedge_cfg.mr_vol_target_pct == Some(mvt)
                                    && (c.hedge_cfg.hedge_tp_atr_mult - tp).abs() < 1e-12
                                    && c.hedge_cfg.primary_min_ker == Some(pk)
                            }));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn test_build_candidates_h1_local_plateau() {
        let groups = ModelGroupSpec::build_model_groups(Timeframe::H1);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].label, "M0_H20_T35_D2_L16");

        let all_cands = EvolveCandidate::build_candidates(Timeframe::H1, &groups);
        assert_eq!(all_cands.len(), 11);
        assert_eq!(all_cands.iter().filter(|c| c.is_baseline).count(), 1);
        assert_eq!(all_cands.iter().filter(|c| !c.is_baseline).count(), 10);

        for (idx, c) in all_cands.iter().enumerate() {
            assert_eq!(c.id, idx);
            assert_eq!(c.group_idx, 0);
            assert_eq!(c.is_baseline, idx == 0);
            if idx > 0 {
                assert_eq!(
                    c.position_sizing,
                    Some(PositionSizing::PercentOfInitialCapital(0.10))
                );
            }
        }

        assert_eq!(all_cands[0].label, "BASELINE_R2_HEDGE");
        assert!(all_cands[0].position_sizing.is_none());
        assert_eq!(all_cands[0].hedge_cfg.atr_window, Some(32));

        assert_eq!(all_cands[1].label, "H1_ATR30");
        assert_eq!(all_cands[1].hedge_cfg.atr_window, Some(30));
        assert_eq!(all_cands[2].label, "H1_ATR34");
        assert_eq!(all_cands[2].hedge_cfg.atr_window, Some(34));

        assert_eq!(all_cands[3].label, "H1_BSS44");
        assert_eq!(all_cands[3].hedge_cfg.bear_short_size_mult, Some(4.4));
        assert_eq!(all_cands[4].label, "H1_BSS48");
        assert_eq!(all_cands[4].hedge_cfg.bear_short_size_mult, Some(4.8));

        assert_eq!(all_cands[5].label, "H1_CM03");
        assert_eq!(all_cands[5].hedge_cfg.counter_macro_size_mult, Some(0.03));
        assert_eq!(all_cands[6].label, "H1_CM07");
        assert_eq!(all_cands[6].hedge_cfg.counter_macro_size_mult, Some(0.07));

        assert_eq!(all_cands[7].label, "H1_ME345");
        assert_eq!(all_cands[7].hedge_cfg.macro_ema_window, Some(345));
        assert_eq!(all_cands[8].label, "H1_ME355");
        assert_eq!(all_cands[8].hedge_cfg.macro_ema_window, Some(355));

        assert_eq!(all_cands[9].label, "H1_HY33");
        assert!((all_cands[9].hedge_cfg.hysteresis_frac - 0.33).abs() < 1e-12);
        assert_eq!(all_cands[10].label, "H1_HY37");
        assert!((all_cands[10].hedge_cfg.hysteresis_frac - 0.37).abs() < 1e-12);
    }

    #[test]
    fn test_build_candidates_m15_local_plateau() {
        let groups = ModelGroupSpec::build_model_groups(Timeframe::M15);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].label, "E0_H32_H64_W50");

        let all_cands = EvolveCandidate::build_candidates(Timeframe::M15, &groups);
        assert_eq!(all_cands.len(), 7);
        assert_eq!(all_cands.iter().filter(|c| c.is_baseline).count(), 1);
        assert_eq!(all_cands.iter().filter(|c| !c.is_baseline).count(), 6);

        let base_cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::M15), true);
        let poic10 = Some(PositionSizing::PercentOfInitialCapital(0.10));

        for (idx, c) in all_cands.iter().enumerate() {
            assert_eq!(c.id, idx);
            assert_eq!(c.group_idx, 0);
            assert_eq!(c.is_baseline, idx == 0);
            if idx > 0 {
                assert_eq!(c.position_sizing, poic10);
            }
        }

        let b = &all_cands[0];
        assert_eq!(b.label, "BASELINE_M15");
        assert_eq!(b.hedge_cfg, base_cfg);
        assert!(b.position_sizing.is_none());

        let expected_labels = [
            "BASELINE_M15",
            "M15_CM12",
            "M15_V25_SZ37",
            "M15_MSL12",
            "M15_SL34",
            "M15_VT19",
            "M15_BSS32",
        ];
        for (c, exp_label) in all_cands.iter().zip(expected_labels.iter()) {
            assert_eq!(c.label, *exp_label);
        }

        assert_eq!(all_cands[1].hedge_cfg.counter_macro_size_mult, Some(0.12));
        assert!((all_cands[2].hedge_cfg.vol_max_mult - 0.25).abs() < 1e-12);
        assert!((all_cands[2].hedge_cfg.hedge_size_mult - 3.7).abs() < 1e-12);
        assert_eq!(all_cands[3].hedge_cfg.max_sl_pct, Some(0.012));
        assert!((all_cands[4].hedge_cfg.primary_sl_atr_mult - 3.4).abs() < 1e-12);
        assert!((all_cands[4].hedge_cfg.hedge_sl_atr_mult - 3.4).abs() < 1e-12);
        assert_eq!(all_cands[5].hedge_cfg.vol_target_pct, Some(0.00019));
        assert_eq!(all_cands[6].hedge_cfg.bear_short_size_mult, Some(3.20));
    }

    #[test]
    fn test_build_candidates_d1_grid() {
        let groups = ModelGroupSpec::build_model_groups(Timeframe::D1);
        assert_eq!(groups.len(), 7);
        assert_eq!(groups[0].label, "D1_H3_T35_D2_L22");

        let all_cands = EvolveCandidate::build_candidates(Timeframe::D1, &groups);
        assert_eq!(all_cands.iter().filter(|c| c.is_baseline).count(), 1);
        let g0_non_base: Vec<&EvolveCandidate> = all_cands
            .iter()
            .filter(|c| c.group_idx == 0 && !c.is_baseline)
            .collect();
        let per_group = g0_non_base.len();
        assert_eq!(per_group, 233);
        assert_eq!(all_cands.len(), groups.len() * per_group + 1);
        assert_eq!(
            all_cands.iter().filter(|c| c.group_idx == 0).count(),
            per_group + 1
        );

        let expected_base = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::D1), true);
        for (idx, c) in all_cands.iter().enumerate() {
            assert_eq!(c.id, idx);
            if idx == 0 {
                assert!(c.is_baseline);
                assert_eq!(c.label, "BASELINE_R2_HEDGE");
                assert_eq!(c.hedge_cfg, expected_base);
                assert_eq!(
                    c.position_sizing,
                    Some(PositionSizing::PercentOfInitialCapital(0.10))
                );
            } else {
                assert!(!c.is_baseline);
                assert!(c.position_sizing.is_some());
            }
        }

        let c01 = &g0_non_base[0].hedge_cfg;
        assert_eq!(
            g0_non_base[0].position_sizing,
            Some(PositionSizing::PercentOfInitialCapital(0.10))
        );
        assert_eq!(c01.vol_target_pct, Some(0.011));
        assert_eq!(c01.max_sl_pct, Some(0.022));
        assert_eq!(c01.trailing_atr_mult, Some(1.6));
        assert_eq!(c01.trail_activate_atr_mult, Some(1.6));
        assert_eq!(c01.primary_tp_atr_mult, None);
        assert_eq!(c01.macro_ema_window, Some(100));
        assert_eq!(c01.counter_macro_size_mult, Some(0.35));
        assert_eq!(c01.mr_vol_target_pct, Some(0.008));
        assert!((c01.hedge_size_mult - 1.2).abs() < 1e-12);
        assert!((c01.hedge_entry_z - 1.55).abs() < 1e-12);
        assert!((c01.hedge_tp_atr_mult - 2.4).abs() < 1e-12);
        assert!((c01.hedge_sl_atr_mult - 1.4).abs() < 1e-12);
        assert!((c01.primary_sl_atr_mult - 1.5).abs() < 1e-12);
        assert!((c01.mr_rsi_low - 36.0).abs() < 1e-12);
        assert!((c01.mr_rsi_high - 64.0).abs() < 1e-12);
        assert_eq!(c01.mr_max_ker, Some(0.45));
        assert_eq!(c01.primary_min_ker, Some(0.25));
        assert_eq!(c01.bear_short_th_scale, Some(0.70));
        assert_eq!(c01.bear_short_size_mult, Some(1.0));
        assert_eq!(c01.primary_cooldown_bars, 1);
        assert_eq!(c01.min_hold_bars, 2);
        assert!(!c01.mr_align_macro);
        assert!(c01.mr_block_against_primary);

        for (i, a) in g0_non_base.iter().enumerate() {
            for b in g0_non_base.iter().skip(i + 1) {
                assert!(a.hedge_cfg != b.hedge_cfg || a.position_sizing != b.position_sizing);
                assert_ne!(a.label, b.label);
            }
            assert_eq!(a.hedge_cfg.min_hold_bars, 2);
            assert_eq!(a.hedge_cfg.primary_tp_atr_mult, None);
            assert_eq!(a.hedge_cfg.macro_ema_window, Some(100));
            assert!((a.hedge_cfg.primary_sl_atr_mult - 1.5).abs() < 1e-12);
            assert!(!a.hedge_cfg.mr_align_macro);
            assert!(!a.label.contains("_MRA"));
            assert_eq!(a.hedge_cfg.primary_cooldown_bars, 1);
            assert!(a.hedge_cfg.mr_require_rejection);
            assert!(a.hedge_cfg.mr_block_against_primary);
            assert_eq!(a.hedge_cfg.mr_max_ker, Some(0.45));
            assert!(!matches!(
                a.hedge_cfg.max_sl_pct,
                Some(v) if (v - 0.035).abs() < 1e-9 || (v - 0.045).abs() < 1e-9 || (v - 0.055).abs() < 1e-9
            ));
            assert!(a.hedge_cfg.max_sl_pct.is_some());
            assert!(!matches!(
                a.hedge_cfg.primary_min_ker,
                None | Some(0.15) | Some(0.20)
            ));
            assert!(a.hedge_cfg.mr_vol_target_pct.unwrap() <= 0.009 + 1e-12);
        }

        let dd_variants = [
            PositionSizing::DrawdownGovernedInitialCapital {
                pct: 0.10,
                max_dd_pct: 0.28,
                gamma: 1.2,
                min_scale: 0.55,
            },
            PositionSizing::DrawdownGovernedInitialCapital {
                pct: 0.11,
                max_dd_pct: 0.25,
                gamma: 1.2,
                min_scale: 0.50,
            },
            PositionSizing::DrawdownGovernedInitialCapital {
                pct: 0.11,
                max_dd_pct: 0.28,
                gamma: 1.0,
                min_scale: 0.55,
            },
            PositionSizing::DrawdownGovernedInitialCapital {
                pct: 0.12,
                max_dd_pct: 0.25,
                gamma: 1.2,
                min_scale: 0.50,
            },
        ];

        for dd in &dd_variants {
            let dd_cands: Vec<&EvolveCandidate> = g0_non_base
                .iter()
                .copied()
                .filter(|c| c.position_sizing.as_ref() == Some(dd))
                .collect();
            assert!(!dd_cands.is_empty());
            for bst in [0.60, 0.65, 0.70] {
                for bss in [1.0, 1.15, 1.25] {
                    assert!(dd_cands.iter().any(|c| {
                        c.hedge_cfg.bear_short_th_scale == Some(bst)
                            && c.hedge_cfg.bear_short_size_mult == Some(bss)
                    }));
                }
            }
            for tr in [1.6, 1.7, 1.8] {
                assert!(dd_cands
                    .iter()
                    .any(|c| c.hedge_cfg.trailing_atr_mult == Some(tr)));
            }
            for z in [1.50, 1.55, 1.60] {
                assert!(dd_cands
                    .iter()
                    .any(|c| (c.hedge_cfg.hedge_entry_z - z).abs() < 1e-12));
            }
            for htp in [2.4, 2.5] {
                assert!(dd_cands
                    .iter()
                    .any(|c| (c.hedge_cfg.hedge_tp_atr_mult - htp).abs() < 1e-12));
            }
            for mvt in [0.008, 0.009] {
                assert!(dd_cands
                    .iter()
                    .any(|c| c.hedge_cfg.mr_vol_target_pct == Some(mvt)));
            }
            for vt in [0.011, 0.012] {
                assert!(dd_cands
                    .iter()
                    .any(|c| c.hedge_cfg.vol_target_pct == Some(vt)));
            }
            for msl in [0.022, 0.023] {
                assert!(dd_cands
                    .iter()
                    .any(|c| c.hedge_cfg.max_sl_pct == Some(msl)));
            }
            for cm in [0.35, 0.45] {
                assert!(dd_cands
                    .iter()
                    .any(|c| c.hedge_cfg.counter_macro_size_mult == Some(cm)));
            }
        }

        let focused_tail = &g0_non_base[g0_non_base.len() - 48..g0_non_base.len() - 36];
        assert_eq!(
            focused_tail
                .iter()
                .filter(|c| c.label.contains("_DD10_28_"))
                .count(),
            6
        );
        assert_eq!(
            focused_tail
                .iter()
                .filter(|c| c.label.contains("_DD11_28_"))
                .count(),
            6
        );
        for tag in [
            "_VT12_", "_VT13_", "_MSL22_", "_MSL23_", "_TR16_", "_TR17_", "_BST55_", "_BST60_",
            "_BSS115_", "_BSS130_", "_CM45_", "_CM55_", "_Z150_", "_Z155_", "_HTP24_", "_HTP25_",
            "_MVT8", "_MVT9",
        ] {
            assert!(focused_tail.iter().any(|c| c.label.contains(tag)));
        }

        let bridge_tail = &g0_non_base[g0_non_base.len() - 36..g0_non_base.len() - 20];
        assert_eq!(
            bridge_tail
                .iter()
                .filter(|c| c.label.contains("_DD10_25_"))
                .count(),
            8
        );
        assert_eq!(
            bridge_tail
                .iter()
                .filter(|c| c.label.contains("_DD10_28_"))
                .count(),
            8
        );
        for tag in [
            "_VT115_", "_VT120_", "_VT125_", "_MSL22_", "_MSL23_", "_TR16_", "_TR17_", "_TA16_",
            "_TA17_", "_PK25_", "_PK26_", "_BST55_", "_BST60_", "_BSS115_", "_BSS125_", "_CM45_",
            "_CM50_", "_Z150_", "_Z155_", "_HSL12_", "_HSL13_", "_HSL14_", "_HTP21_", "_HTP24_",
            "_EZ0_", "_EZ20_", "_MVT8", "_MVT9",
        ] {
            assert!(bridge_tail.iter().any(|c| c.label.contains(tag)));
        }

        let fine_tail = &g0_non_base[g0_non_base.len() - 20..g0_non_base.len() - 8];
        assert_eq!(
            fine_tail
                .iter()
                .filter(|c| c.label.contains("_DD10_28_"))
                .count(),
            6
        );
        assert_eq!(
            fine_tail
                .iter()
                .filter(|c| c.label.contains("_DD11_28_"))
                .count(),
            6
        );
        for tag in [
            "_VT115_", "_VT120_", "_MSL22_", "_MSL23_", "_TR16_", "_TR17_", "_TA165_", "_TA17_",
            "_PK25_", "_PK26_", "_BST50_", "_BST55_", "_BSS125_", "_BSS135_", "_CM50_", "_CM55_",
            "_Z155_", "_Z160_", "_HSL13_", "_HSL14_", "_HTP20_", "_HTP22_", "_EZ0_", "_MVT8",
            "_MVT9",
        ] {
            assert!(fine_tail.iter().any(|c| c.label.contains(tag)));
        }

        let micro_tail = &g0_non_base[g0_non_base.len() - 8..];
        assert_eq!(
            micro_tail
                .iter()
                .filter(|c| c.label.contains("_DD10_25_"))
                .count(),
            4
        );
        assert_eq!(
            micro_tail
                .iter()
                .filter(|c| c.label.contains("_DD10_28_"))
                .count(),
            4
        );
        for tag in [
            "_VT120_", "_VT125_", "_VT130_", "_MSL22_", "_MSL23_", "_TR16_", "_TR17_", "_TA165_",
            "_TA17_", "_PK25_", "_BST55_", "_BSS115_", "_BSS120_", "_CM50_", "_CM55_", "_Z150_",
            "_HSL14_", "_HTP24_", "_EZ0_", "_MVT9",
        ] {
            assert!(micro_tail.iter().any(|c| c.label.contains(tag)));
        }

        assert!(!g0_non_base.iter().any(|c| c.hedge_cfg.mr_align_macro));
    }
}
