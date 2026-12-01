use super::engine::BacktestResult;
use super::equity_point::EquityPoint;
use super::metrics_calculator::MetricsCalculator;
use super::walk_forward_result::WalkForwardResult;
use crate::types::{CompletedTrade, FitnessMetric, Timeframe};

pub struct MultiTfPortfolioCombiner;

impl MultiTfPortfolioCombiner {
    pub fn combine_walk_forward(
        model_name: &str,
        tf_label: &str,
        initial_capital: f64,
        fitness_metric: FitnessMetric,
        per_tf: &[(Timeframe, BacktestResult, BacktestResult)],
    ) -> WalkForwardResult {
        let is_refs: Vec<(&Timeframe, &BacktestResult)> =
            per_tf.iter().map(|(tf, is_res, _)| (tf, is_res)).collect();
        let oos_refs: Vec<(&Timeframe, &BacktestResult)> =
            per_tf.iter().map(|(tf, _, oos_res)| (tf, oos_res)).collect();

        let is_combined = Self::interleave_segment(initial_capital, &is_refs);

        let oos_combined = if is_combined.metrics.final_capital > 0.0 {
            Self::interleave_segment(is_combined.metrics.final_capital, &oos_refs)
        } else {
            BacktestResult {
                metrics: MetricsCalculator::calculate(0.0, &[], &[]),
                trades: Vec::new(),
                equity_curve: Vec::new(),
            }
        };

        WalkForwardResult::new(
            model_name,
            tf_label,
            is_combined,
            oos_combined,
            fitness_metric,
        )
    }

    pub fn interleave_segment(
        target_initial_capital: f64,
        per_tf: &[(&Timeframe, &BacktestResult)],
    ) -> BacktestResult {
        let mut scales = Vec::with_capacity(per_tf.len());
        let mut scaled_trades: Vec<CompletedTrade> = Vec::new();
        let mut timeline = Vec::new();

        for (_tf, res) in per_tf {
            let scale = if res.metrics.initial_capital > 0.0 {
                target_initial_capital / res.metrics.initial_capital
            } else {
                1.0
            };
            scales.push(scale);

            for t in &res.trades {
                let mut scaled = t.clone();
                scaled.quantity *= scale;
                scaled.gross_pnl *= scale;
                scaled.commissions *= scale;
                scaled.funding_paid *= scale;
                scaled.net_pnl *= scale;
                scaled.max_favorable_excursion *= scale;
                scaled.max_adverse_excursion *= scale;
                timeline.push(scaled.exit_timestamp);
                scaled_trades.push(scaled);
            }

            for p in &res.equity_curve {
                timeline.push(p.timestamp);
            }
        }

        if timeline.is_empty() {
            return BacktestResult {
                metrics: MetricsCalculator::calculate(target_initial_capital, &[], &[]),
                trades: Vec::new(),
                equity_curve: Vec::new(),
            };
        }

        scaled_trades.sort_by_key(|t| (t.exit_timestamp, t.entry_timestamp));
        timeline.sort_unstable();
        timeline.dedup();

        let bankruptcy_threshold = (target_initial_capital * 0.001).max(5.0);
        let mut cash_balance = target_initial_capital;
        let mut peak_equity = target_initial_capital;
        let mut is_bankrupt = false;
        let mut trade_cursor = 0usize;
        let mut curve_cursors = vec![0usize; per_tf.len()];
        let mut merged_trades = Vec::with_capacity(scaled_trades.len());
        let mut merged_curve = Vec::with_capacity(timeline.len());

        for (idx, &ts) in timeline.iter().enumerate() {
            while trade_cursor < scaled_trades.len()
                && scaled_trades[trade_cursor].exit_timestamp <= ts
            {
                if !is_bankrupt && cash_balance > bankruptcy_threshold {
                    let t = &scaled_trades[trade_cursor];
                    cash_balance += t.net_pnl;
                    merged_trades.push(t.clone());
                    if cash_balance <= bankruptcy_threshold {
                        is_bankrupt = true;
                    }
                } else {
                    is_bankrupt = true;
                }
                trade_cursor += 1;
            }

            let mut unrealized_sum = 0.0;
            if !is_bankrupt {
                for (k, (_tf, res)) in per_tf.iter().enumerate() {
                    let curve = &res.equity_curve;
                    if curve.is_empty() {
                        continue;
                    }
                    let first_ts = curve[0].timestamp;
                    let last_ts = curve[curve.len() - 1].timestamp;
                    if ts < first_ts || ts > last_ts {
                        continue;
                    }
                    let cursor = &mut curve_cursors[k];
                    while *cursor + 1 < curve.len() && curve[*cursor + 1].timestamp <= ts {
                        *cursor += 1;
                    }
                    let p = &curve[*cursor];
                    if p.timestamp <= ts {
                        unrealized_sum += scales[k] * (p.equity - p.balance);
                    }
                }
            }

            let equity = cash_balance + unrealized_sum;
            if equity > peak_equity {
                peak_equity = equity;
            }
            let drawdown_nominal = (peak_equity - equity).max(0.0);
            let drawdown_pct = if peak_equity > 0.0 {
                (drawdown_nominal / peak_equity) * 100.0
            } else {
                0.0
            };

            merged_curve.push(EquityPoint {
                timestamp: ts,
                candle_idx: idx,
                balance: cash_balance,
                equity,
                drawdown_nominal,
                drawdown_pct,
            });
        }

        let max_idx = merged_curve.len().saturating_sub(1);
        for t in &mut merged_trades {
            t.entry_candle_idx = merged_curve
                .partition_point(|p| p.timestamp < t.entry_timestamp)
                .min(max_idx);
            t.exit_candle_idx = merged_curve
                .partition_point(|p| p.timestamp < t.exit_timestamp)
                .min(max_idx);
        }

        let metrics =
            MetricsCalculator::calculate(target_initial_capital, &merged_trades, &merged_curve);

        BacktestResult {
            metrics,
            trades: merged_trades,
            equity_curve: merged_curve,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{PositionSide, TradeRegime};

    fn make_trade(
        entry_ts: i64,
        exit_ts: i64,
        net_pnl: f64,
        gross_pnl: f64,
        commissions: f64,
        quantity: f64,
    ) -> CompletedTrade {
        CompletedTrade {
            side: PositionSide::Long,
            entry_timestamp: entry_ts,
            exit_timestamp: exit_ts,
            entry_price: 100.0,
            exit_price: 100.0 + net_pnl,
            quantity,
            gross_pnl,
            commissions,
            funding_paid: 0.0,
            net_pnl,
            return_pct: 0.0,
            duration_bars: 1,
            duration_millis: exit_ts - entry_ts,
            max_favorable_excursion: net_pnl.max(0.0),
            max_adverse_excursion: net_pnl.min(0.0),
            exit_reason: "Signal".to_string(),
            entry_candle_idx: 0,
            exit_candle_idx: 0,
            regime: TradeRegime::PrimaryTrend,
        }
    }

    fn make_result(
        initial_capital: f64,
        trades: Vec<CompletedTrade>,
        curve: Vec<EquityPoint>,
    ) -> BacktestResult {
        let metrics = MetricsCalculator::calculate(initial_capital, &trades, &curve);
        BacktestResult {
            metrics,
            trades,
            equity_curve: curve,
        }
    }

    #[test]
    fn test_interleave_chronological_and_unrealized() {
        let t_m15 = make_trade(100, 300, 50.0, 55.0, 5.0, 2.0);
        let curve_m15 = vec![
            EquityPoint::new(100, 0, 1000.0, 1000.0, 0.0, 0.0),
            EquityPoint::new(200, 1, 1000.0, 1030.0, 0.0, 0.0),
            EquityPoint::new(300, 2, 1050.0, 1050.0, 0.0, 0.0),
            EquityPoint::new(400, 3, 1050.0, 1050.0, 0.0, 0.0),
        ];
        let res_m15 = make_result(1000.0, vec![t_m15], curve_m15);

        let t_h1 = make_trade(150, 250, 100.0, 110.0, 10.0, 4.0);
        let curve_h1 = vec![
            EquityPoint::new(150, 0, 2000.0, 2000.0, 0.0, 0.0),
            EquityPoint::new(250, 1, 2100.0, 2100.0, 0.0, 0.0),
            EquityPoint::new(350, 2, 2100.0, 2100.0, 0.0, 0.0),
        ];
        let res_h1 = make_result(2000.0, vec![t_h1], curve_h1);

        let combined = MultiTfPortfolioCombiner::interleave_segment(
            1000.0,
            &[(&Timeframe::M15, &res_m15), (&Timeframe::H1, &res_h1)],
        );

        assert_eq!(combined.trades.len(), 2);
        assert_eq!(combined.trades[0].exit_timestamp, 250);
        assert!((combined.trades[0].net_pnl - 50.0).abs() < 1e-9);
        assert!((combined.trades[0].quantity - 2.0).abs() < 1e-9);
        assert_eq!(combined.trades[1].exit_timestamp, 300);
        assert!((combined.trades[1].net_pnl - 50.0).abs() < 1e-9);

        let p200 = combined
            .equity_curve
            .iter()
            .find(|p| p.timestamp == 200)
            .unwrap();
        assert!((p200.balance - 1000.0).abs() < 1e-9);
        assert!((p200.equity - 1030.0).abs() < 1e-9);

        let p250 = combined
            .equity_curve
            .iter()
            .find(|p| p.timestamp == 250)
            .unwrap();
        assert!((p250.balance - 1050.0).abs() < 1e-9);
        assert!((p250.equity - 1080.0).abs() < 1e-9);

        let p300 = combined
            .equity_curve
            .iter()
            .find(|p| p.timestamp == 300)
            .unwrap();
        assert!((p300.balance - 1100.0).abs() < 1e-9);
        assert!((p300.equity - 1100.0).abs() < 1e-9);

        assert_eq!(combined.trades[0].entry_candle_idx, 1);
        assert_eq!(combined.trades[0].exit_candle_idx, 3);
        assert_eq!(combined.trades[1].entry_candle_idx, 0);
        assert_eq!(combined.trades[1].exit_candle_idx, 4);
    }

    #[test]
    fn test_combine_walk_forward_oos_capital_scaling() {
        let is_m15 = make_result(
            1000.0,
            vec![make_trade(100, 200, 200.0, 200.0, 0.0, 1.0)],
            vec![
                EquityPoint::new(100, 0, 1000.0, 1000.0, 0.0, 0.0),
                EquityPoint::new(200, 1, 1200.0, 1200.0, 0.0, 0.0),
            ],
        );
        let oos_m15 = make_result(
            1000.0,
            vec![make_trade(300, 400, 100.0, 100.0, 0.0, 1.0)],
            vec![
                EquityPoint::new(300, 0, 1000.0, 1000.0, 0.0, 0.0),
                EquityPoint::new(400, 1, 1100.0, 1100.0, 0.0, 0.0),
            ],
        );

        let is_h1 = make_result(
            1000.0,
            vec![make_trade(100, 250, 300.0, 300.0, 0.0, 1.0)],
            vec![
                EquityPoint::new(100, 0, 1000.0, 1000.0, 0.0, 0.0),
                EquityPoint::new(250, 1, 1300.0, 1300.0, 0.0, 0.0),
            ],
        );
        let oos_h1 = make_result(
            1000.0,
            vec![make_trade(300, 450, 200.0, 200.0, 0.0, 1.0)],
            vec![
                EquityPoint::new(300, 0, 1000.0, 1000.0, 0.0, 0.0),
                EquityPoint::new(450, 1, 1200.0, 1200.0, 0.0, 0.0),
            ],
        );

        let wf = MultiTfPortfolioCombiner::combine_walk_forward(
            "TestModel",
            "15m+1H",
            1000.0,
            FitnessMetric::CompositeAllianz,
            &[
                (Timeframe::M15, is_m15, oos_m15),
                (Timeframe::H1, is_h1, oos_h1),
            ],
        );

        assert!((wf.is_result.metrics.initial_capital - 1000.0).abs() < 1e-9);
        assert!((wf.is_result.metrics.final_capital - 1500.0).abs() < 1e-9);
        assert!((wf.oos_result.metrics.initial_capital - 1500.0).abs() < 1e-9);
        assert!((wf.oos_result.metrics.final_capital - 1950.0).abs() < 1e-9);
        assert_eq!(wf.oos_result.trades.len(), 2);
        assert!((wf.oos_result.trades[0].net_pnl - 150.0).abs() < 1e-9);
        assert!((wf.oos_result.trades[1].net_pnl - 300.0).abs() < 1e-9);
    }
}
