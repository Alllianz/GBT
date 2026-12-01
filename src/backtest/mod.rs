pub mod annualization;
pub mod close_equity_evaluator;
pub mod composite_score;
pub mod config;
pub mod engine;
pub mod equity_point;
pub mod execution;
pub mod execution_engine;
pub mod full_backtest_runner;
pub mod metrics;
pub mod metrics_calculator;
pub mod multi_tf_combiner;
pub mod portfolio;
pub mod purged_pipeline_runner;
pub mod report;
pub mod robustness;
pub mod sharpe;
pub mod stagnation_metric;
pub mod strategy;
pub mod walk_forward_result;

pub use annualization::{AnnualizationConfig, AnnualizationInferer};
pub use close_equity_evaluator::{CloseEquityEvaluator, CloseEquitySnapshot};
pub use composite_score::CompositeScoreCalculator;
pub use config::BacktestConfig;
pub use engine::{BacktestEngine, BacktestResult};
pub use equity_point::EquityPoint;
pub use execution::ExecutionEngine;
pub use full_backtest_runner::{FullBacktestResult, FullBacktestRunner};
pub use metrics::BacktestMetrics;
pub use metrics_calculator::MetricsCalculator;
pub use multi_tf_combiner::MultiTfPortfolioCombiner;
pub use portfolio::Portfolio;
pub use purged_pipeline_runner::{PurgedPipelineResult, PurgedPipelineRunner};
pub use report::BacktestReport;
pub use robustness::RobustnessCalculator;
pub use sharpe::SharpeSortinoCalculator;
pub use stagnation_metric::{
    compute_stagnation_stats, compute_stagnation_stats_with_initial_capital, max_stagnation_ratio,
    max_stagnation_ratio_with_initial_capital, StagnationStats,
};
pub use strategy::Strategy;
pub use walk_forward_result::{WalkForwardMetrics, WalkForwardResult};
