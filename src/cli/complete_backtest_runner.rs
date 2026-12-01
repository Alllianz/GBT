use rusqlite::Connection;
use crate::backtest::{
    max_stagnation_ratio_with_initial_capital, BacktestResult, MultiTfPortfolioCombiner,
    WalkForwardResult,
};
use crate::types::{CompletedTrade, FitnessMetric, PositionSide, Timeframe};
use super::backtest_presenter::BacktestPresenter;
use super::gbt_benchmark_runner::{GbtBenchmarkOutcome, GbtBenchmarkRunner};

pub struct CompleteBacktestRunner;

impl CompleteBacktestRunner {
    pub fn run(conn: &Connection, hedge: bool, save_dashboard: bool) -> Result<(), String> {
        Self::run_with_timeframes(
            conn,
            &[Timeframe::D1, Timeframe::H4, Timeframe::H1],
            hedge,
            save_dashboard,
        )
    }

    pub fn run_with_timeframes(
        conn: &Connection,
        timeframes: &[Timeframe],
        hedge: bool,
        save_dashboard: bool,
    ) -> Result<(), String> {
        if timeframes.is_empty() {
            return Err("Debe seleccionar al menos un timeframe para Backtest Completo.".to_string());
        }

        let label = timeframes
            .iter()
            .map(|&tf| Self::timeframe_label(tf))
            .collect::<Vec<_>>()
            .join("+");

        let mut outcomes: Vec<GbtBenchmarkOutcome> = Vec::with_capacity(timeframes.len());
        for &tf in timeframes {
            outcomes.push(GbtBenchmarkRunner::run_tf(conn, tf, hedge, false)?);
        }

        let n = outcomes.len() as f64;
        let avg_long = outcomes.iter().map(|o| o.opt_long).sum::<f64>() / n;
        let avg_short = outcomes.iter().map(|o| o.opt_short).sum::<f64>() / n;

        let per_tf: Vec<(Timeframe, BacktestResult, BacktestResult)> = outcomes
            .into_iter()
            .map(|o| (o.tf, o.wf.is_result, o.wf.oos_result))
            .collect();

        let combined_wf = MultiTfPortfolioCombiner::combine_walk_forward(
            "TreeBoost",
            &label,
            10_000.0,
            FitnessMetric::CompositeAllianz,
            &per_tf,
        );

        Self::print_metrics_line("IS ", &label, hedge, &combined_wf.is_result);
        Self::print_metrics_line("OOS", &label, hedge, &combined_wf.oos_result);
        Self::print_gap_line(&label, hedge, &combined_wf, avg_long, avg_short);

        if save_dashboard {
            let model_slug = if hedge { "treeboost_hedge" } else { "treeboost" };
            BacktestPresenter::present_walk_forward_label(
                "TreeBoost",
                model_slug,
                &label,
                &combined_wf,
                avg_long,
                avg_short,
                combined_wf.oos_result.metrics.composite_score,
                FitnessMetric::CompositeAllianz,
            )
            .map_err(|e| format!("Error presenting complete walk-forward dashboard: {}", e))?;
        }

        Ok(())
    }

    fn timeframe_label(tf: Timeframe) -> &'static str {
        match tf {
            Timeframe::D1 => "1D",
            Timeframe::H4 => "4H",
            Timeframe::H1 => "1H",
            Timeframe::M15 => "15M",
            Timeframe::M5 => "5M",
            _ => tf.as_db_str(),
        }
    }

    fn count_hedge_overlaps(trades: &[CompletedTrade]) -> usize {
        let longs: Vec<&CompletedTrade> = trades
            .iter()
            .filter(|t| t.side == PositionSide::Long)
            .collect();
        let shorts: Vec<&CompletedTrade> = trades
            .iter()
            .filter(|t| t.side == PositionSide::Short)
            .collect();

        let mut overlaps = 0usize;
        for l in &longs {
            for s in &shorts {
                if l.entry_timestamp < s.exit_timestamp && s.entry_timestamp < l.exit_timestamp {
                    overlaps += 1;
                }
            }
        }
        overlaps
    }

    fn safe_ratio(oos: f64, is: f64) -> f64 {
        if is.abs() > 1e-9 && oos.is_finite() && is.is_finite() {
            oos / is
        } else {
            0.0
        }
    }

    fn print_metrics_line(phase: &str, label: &str, hedge: bool, res: &BacktestResult) {
        let m = &res.metrics;
        let overlaps = Self::count_hedge_overlaps(&res.trades);
        let (_, stag_ratio) = max_stagnation_ratio_with_initial_capital(
            &res.equity_curve,
            Some(res.metrics.initial_capital),
        );
        let liq_count = res
            .trades
            .iter()
            .filter(|t| t.exit_reason.contains("Liquidated"))
            .count();
        println!(
            "{} [{}|hedge={}] | PnL%: {:+.2}% | PF: {:.3} | Composite: {:.4} | R2: {:.4} | Sharpe: {:.3} | MaxDD%: {:.2}% | CapDD: {:.2} | Stag: {:.1}% | Trades: {} | WR%: {:.2}% | Comm: {:.2} | Funding: {:.2} | Liq: {} | HedgeOverlaps: {}",
            phase,
            label,
            hedge,
            m.net_profit_pct,
            m.profit_factor,
            m.composite_score,
            m.curve_r2,
            m.sharpe_ratio,
            m.max_drawdown_pct,
            m.capital_to_maxdd_ratio,
            stag_ratio * 100.0,
            m.total_trades,
            m.win_rate_pct,
            m.total_commissions,
            m.total_funding,
            liq_count,
            overlaps,
        );
    }

    fn print_gap_line(
        label: &str,
        hedge: bool,
        wf: &WalkForwardResult,
        avg_long: f64,
        avg_short: f64,
    ) {
        let is_m = &wf.is_result.metrics;
        let oos_m = &wf.oos_result.metrics;
        println!(
            "GAP [{}|hedge={}] | Robustness(OOS/IS): {:.3}x | PnL_Ratio: {:.3}x | PF_Ratio: {:.3}x | Composite_Ratio: {:.3}x | R2_Ratio: {:.3}x | Sharpe_Ratio: {:.3}x | MaxDD_Ratio: {:.3}x | AvgTh: +{:.4}/{:.4}",
            label,
            hedge,
            wf.metrics.robustness_ratio,
            Self::safe_ratio(oos_m.net_profit_pct, is_m.net_profit_pct),
            Self::safe_ratio(oos_m.profit_factor, is_m.profit_factor),
            Self::safe_ratio(oos_m.composite_score, is_m.composite_score),
            Self::safe_ratio(oos_m.curve_r2, is_m.curve_r2),
            Self::safe_ratio(oos_m.sharpe_ratio, is_m.sharpe_ratio),
            Self::safe_ratio(oos_m.max_drawdown_pct, is_m.max_drawdown_pct),
            avg_long,
            avg_short,
        );
    }
}
