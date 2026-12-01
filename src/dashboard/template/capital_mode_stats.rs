use serde_json::{json, Map, Value};
use crate::backtest::WalkForwardResult;
use crate::types::CompletedTrade;
use super::capital_mode_replay::CapitalModeReplayer;

pub struct CapitalModeStatsSerializer;

impl CapitalModeStatsSerializer {
    pub fn build_stats_json(wf: &WalkForwardResult) -> String {
        let pct_wf = CapitalModeReplayer::build_percentual_walk_forward(wf);
        let payload = json!({
            "nominal": Self::build_mode_value(wf),
            "percentual": Self::build_mode_value(&pct_wf),
        });
        serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string())
    }

    fn ret_cls(val: f64) -> &'static str {
        if val >= 0.0 {
            "pos"
        } else {
            "neg"
        }
    }

    fn insert_stat(stats: &mut Map<String, Value>, key: &str, text: String, cls: &'static str) {
        stats.insert(key.to_string(), json!({ "text": text, "cls": cls }));
    }

    fn build_trades_array(trades: &[CompletedTrade]) -> Vec<Value> {
        trades
            .iter()
            .map(|t| {
                json!({
                    "pnl_text": format!("${:.2} ({:+.2}%)", t.net_pnl, t.return_pct),
                    "pnl_cls": Self::ret_cls(t.net_pnl),
                    "comm_text": format!("${:.2}", t.commissions),
                })
            })
            .collect()
    }

    fn build_mode_value(wf: &WalkForwardResult) -> Value {
        let is_m = &wf.is_result.metrics;
        let oos_m = &wf.oos_result.metrics;
        let is_fitness_score = wf.fitness_metric.evaluate(is_m);
        let oos_fitness_score = wf.fitness_metric.evaluate(oos_m);

        let sharpe_ratio_deg = if is_m.sharpe_ratio.abs() > 1e-6 {
            oos_m.sharpe_ratio / is_m.sharpe_ratio
        } else {
            1.0
        };
        let dd_ratio_deg = if is_m.max_drawdown_pct > 0.0 {
            oos_m.max_drawdown_pct / is_m.max_drawdown_pct
        } else {
            1.0
        };

        let is_ret_cls = Self::ret_cls(is_m.net_profit_pct);
        let oos_ret_cls = Self::ret_cls(oos_m.net_profit_pct);

        let mut stats = Map::new();
        Self::insert_stat(&mut stats, "fitness_is", format!("{:.4}", is_fitness_score), "");
        Self::insert_stat(&mut stats, "fitness_oos", format!("{:.4}", oos_fitness_score), "");

        Self::insert_stat(&mut stats, "card_is_trades", format!("{} Trades", is_m.total_trades), "");
        Self::insert_stat(&mut stats, "card_is_ret", format!("{:+0.2}%", is_m.net_profit_pct), is_ret_cls);
        Self::insert_stat(&mut stats, "card_is_sharpe", format!("{:.2}", is_m.sharpe_ratio), "");
        Self::insert_stat(&mut stats, "card_is_dd", format!("{:.2}%", is_m.max_drawdown_pct), "");
        Self::insert_stat(&mut stats, "card_is_pf", format!("{:.2}", is_m.profit_factor), "");
        Self::insert_stat(&mut stats, "card_is_wr", format!("{:.1}%", is_m.win_rate_pct), "");
        Self::insert_stat(&mut stats, "card_is_r2", format!("{:.3}", is_m.curve_r2), "");
        Self::insert_stat(&mut stats, "card_is_comp", format!("{:.2}", is_m.composite_score), "");

        Self::insert_stat(&mut stats, "card_oos_trades", format!("{} Trades", oos_m.total_trades), "");
        Self::insert_stat(&mut stats, "card_oos_ret", format!("{:+0.2}%", oos_m.net_profit_pct), oos_ret_cls);
        Self::insert_stat(&mut stats, "card_oos_sharpe", format!("{:.2}", oos_m.sharpe_ratio), "");
        Self::insert_stat(&mut stats, "card_oos_dd", format!("{:.2}%", oos_m.max_drawdown_pct), "");
        Self::insert_stat(&mut stats, "card_oos_pf", format!("{:.2}", oos_m.profit_factor), "");
        Self::insert_stat(&mut stats, "card_oos_wr", format!("{:.1}%", oos_m.win_rate_pct), "");
        Self::insert_stat(&mut stats, "card_oos_r2", format!("{:.3}", oos_m.curve_r2), "");
        Self::insert_stat(&mut stats, "card_oos_comp", format!("{:.2}", oos_m.composite_score), "");

        Self::insert_stat(&mut stats, "tbl_fit_is", format!("{:.4}", is_fitness_score), "");
        Self::insert_stat(&mut stats, "tbl_fit_oos", format!("{:.4}", oos_fitness_score), "");
        Self::insert_stat(&mut stats, "tbl_fit_deg", "-".to_string(), "");
        Self::insert_stat(&mut stats, "tbl_ret_is", format!("{:+0.2}%", is_m.net_profit_pct), is_ret_cls);
        Self::insert_stat(&mut stats, "tbl_ret_oos", format!("{:+0.2}%", oos_m.net_profit_pct), oos_ret_cls);
        Self::insert_stat(&mut stats, "tbl_ret_rob", format!("{:.2}x", wf.metrics.robustness_ratio), "");
        Self::insert_stat(&mut stats, "tbl_comp_is", format!("{:.4}", is_m.composite_score), "");
        Self::insert_stat(&mut stats, "tbl_comp_oos", format!("{:.4}", oos_m.composite_score), "");
        Self::insert_stat(&mut stats, "tbl_capdd_is", format!("{:.3}", is_m.capital_to_maxdd_ratio), "");
        Self::insert_stat(&mut stats, "tbl_capdd_oos", format!("{:.3}", oos_m.capital_to_maxdd_ratio), "");
        Self::insert_stat(&mut stats, "tbl_fincap_is", format!("${:.2}", is_m.final_capital), "");
        Self::insert_stat(&mut stats, "tbl_fincap_oos", format!("${:.2}", oos_m.final_capital), "");
        Self::insert_stat(&mut stats, "tbl_sharpe_is", format!("{:.3}", is_m.sharpe_ratio), "");
        Self::insert_stat(&mut stats, "tbl_sharpe_oos", format!("{:.3}", oos_m.sharpe_ratio), "");
        Self::insert_stat(&mut stats, "tbl_sharpe_deg", format!("{:.2}x", sharpe_ratio_deg), "");
        Self::insert_stat(&mut stats, "tbl_sortino_is", format!("{:.3}", is_m.sortino_ratio), "");
        Self::insert_stat(&mut stats, "tbl_sortino_oos", format!("{:.3}", oos_m.sortino_ratio), "");
        Self::insert_stat(&mut stats, "tbl_dd_is", format!("{:.2}%", is_m.max_drawdown_pct), "");
        Self::insert_stat(&mut stats, "tbl_dd_oos", format!("{:.2}%", oos_m.max_drawdown_pct), "");
        Self::insert_stat(&mut stats, "tbl_dd_deg", format!("{:.2}x", dd_ratio_deg), "");
        Self::insert_stat(&mut stats, "tbl_pf_is", format!("{:.3}", is_m.profit_factor), "");
        Self::insert_stat(&mut stats, "tbl_pf_oos", format!("{:.3}", oos_m.profit_factor), "");
        Self::insert_stat(&mut stats, "tbl_wr_is", format!("{:.2}%", is_m.win_rate_pct), "");
        Self::insert_stat(&mut stats, "tbl_wr_oos", format!("{:.2}%", oos_m.win_rate_pct), "");
        Self::insert_stat(&mut stats, "tbl_payoff_is", format!("{:.3}", is_m.payoff_ratio), "");
        Self::insert_stat(&mut stats, "tbl_payoff_oos", format!("{:.3}", oos_m.payoff_ratio), "");
        Self::insert_stat(&mut stats, "tbl_r2_is", format!("{:.4}", is_m.curve_r2), "");
        Self::insert_stat(&mut stats, "tbl_r2_oos", format!("{:.4}", oos_m.curve_r2), "");
        Self::insert_stat(&mut stats, "tbl_trades_is", format!("{}", is_m.total_trades), "");
        Self::insert_stat(&mut stats, "tbl_trades_oos", format!("{}", oos_m.total_trades), "");
        Self::insert_stat(&mut stats, "tbl_comm_is", format!("${:.2}", is_m.total_commissions), "");
        Self::insert_stat(&mut stats, "tbl_comm_oos", format!("${:.2}", oos_m.total_commissions), "");

        json!({
            "stats": Value::Object(stats),
            "trades": {
                "is": Self::build_trades_array(&wf.is_result.trades),
                "oos": Self::build_trades_array(&wf.oos_result.trades),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backtest::{BacktestResult, EquityPoint, MetricsCalculator};
    use crate::types::{FitnessMetric, PositionSide, TradeRegime};

    fn make_trade(entry_idx: usize, exit_idx: usize, net_pnl: f64, comm: f64) -> CompletedTrade {
        CompletedTrade {
            side: PositionSide::Long,
            entry_timestamp: (entry_idx as i64 + 1) * 3600_000,
            exit_timestamp: (exit_idx as i64 + 1) * 3600_000,
            entry_price: 100.0,
            exit_price: 100.0 + net_pnl,
            quantity: 10.0,
            gross_pnl: net_pnl + comm,
            commissions: comm,
            funding_paid: 0.0,
            net_pnl,
            return_pct: (net_pnl / 1000.0) * 100.0,
            duration_bars: exit_idx.saturating_sub(entry_idx),
            duration_millis: (exit_idx.saturating_sub(entry_idx) as i64) * 3600_000,
            max_favorable_excursion: 0.0,
            max_adverse_excursion: 0.0,
            exit_reason: "Take Profit".to_string(),
            entry_candle_idx: entry_idx,
            exit_candle_idx: exit_idx,
            regime: TradeRegime::PrimaryTrend,
        }
    }

    #[test]
    fn test_build_stats_json_contains_all_keys_and_modes() {
        let is_curve = vec![
            EquityPoint::new(1_000, 0, 10_000.0, 10_000.0, 0.0, 0.0),
            EquityPoint::new(2_000, 1, 15_000.0, 15_000.0, 0.0, 0.0),
            EquityPoint::new(3_000, 2, 15_000.0, 15_000.0, 0.0, 0.0),
            EquityPoint::new(4_000, 3, 20_000.0, 20_000.0, 0.0, 0.0),
        ];
        let is_trades = vec![
            make_trade(0, 1, 5_000.0, 10.0),
            make_trade(2, 3, 5_000.0, 10.0),
        ];
        let is_res = BacktestResult {
            metrics: MetricsCalculator::calculate(10_000.0, &is_trades, &is_curve),
            trades: is_trades,
            equity_curve: is_curve,
        };

        let oos_curve = vec![
            EquityPoint::new(5_000, 4, 10_000.0, 10_000.0, 0.0, 0.0),
            EquityPoint::new(6_000, 5, 9_000.0, 9_000.0, 1_000.0, 10.0),
        ];
        let oos_trades = vec![make_trade(4, 5, -1_000.0, 5.0)];
        let oos_res = BacktestResult {
            metrics: MetricsCalculator::calculate(10_000.0, &oos_trades, &oos_curve),
            trades: oos_trades,
            equity_curve: oos_curve,
        };

        let wf = WalkForwardResult::new(
            "TestModel",
            "1h",
            is_res,
            oos_res,
            FitnessMetric::CompositeAllianz,
        );
        let raw = CapitalModeStatsSerializer::build_stats_json(&wf);
        let parsed: Value = serde_json::from_str(&raw).expect("valid json");

        assert_eq!(parsed["nominal"]["stats"]["card_is_ret"]["cls"], "pos");
        assert_eq!(parsed["nominal"]["stats"]["card_oos_ret"]["cls"], "neg");
        assert_eq!(parsed["nominal"]["stats"]["tbl_fincap_is"]["text"], "$20000.00");
        assert_eq!(parsed["percentual"]["stats"]["tbl_fincap_is"]["text"], "$22500.00");
        assert_eq!(parsed["nominal"]["trades"]["is"][1]["comm_text"], "$10.00");
        assert_eq!(parsed["percentual"]["trades"]["is"][1]["comm_text"], "$15.00");
        assert_eq!(parsed["nominal"]["trades"]["oos"][0]["pnl_cls"], "neg");
        assert_eq!(parsed["nominal"]["stats"].as_object().unwrap().len(), 50);
        assert_eq!(parsed["percentual"]["stats"].as_object().unwrap().len(), 50);
    }
}
