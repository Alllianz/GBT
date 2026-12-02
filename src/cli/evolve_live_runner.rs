use rusqlite::Connection;
use crate::backtest::{BacktestConfig, BacktestEngine};
use crate::downloader::DownloaderService;
use crate::features::{
    D1FeatureMatrix, H1FeatureMatrix, H4FeatureMatrix, M15FeatureMatrix, TrainTestSplit,
};
use crate::live::live_runner::LiveNetworkFilter;
use crate::live::LiveRunner;
use crate::models::{TreeBoostModel, TreeBoostModelMeta, TreeBoostPersistence, TreeBoostStrategy};
use crate::storage::{DbConfig, DbConnection, KlineRepository};
use crate::types::{FitnessMetric, PositionSizing, Timeframe};
use super::evolve::{EvaluatedCandidate, EvolveCandidate, EvolveReport, ModelGroupSpec};
use super::threshold_calibration_helper::ThresholdCalibrationHelper;

pub struct EvolveLiveRunner;

impl EvolveLiveRunner {
    const SYMBOL: &'static str = "BTCUSDT";
    const DB_PATH: &'static str = "candles.db";
    pub const LIVE_TFS: [Timeframe; 4] = [
        Timeframe::D1,
        Timeframe::H4,
        Timeframe::H1,
        Timeframe::M15,
    ];

    pub fn train_all_evolved() -> Result<(), String> {
        let mut conn = DbConnection::open(&DbConfig::new(Self::DB_PATH))
            .map_err(|e| format!("DB open error: {}", e))?;
        let downloader = DownloaderService::new(Self::SYMBOL)
            .map_err(|e| format!("Downloader init error: {}", e))?;
        for tf in Self::LIVE_TFS {
            Self::train_evolved_tf(&mut conn, &downloader, tf)?;
        }
        Ok(())
    }

    pub fn run_live(filter: LiveNetworkFilter, server_id: u32) -> Result<(), String> {
        let missing: Vec<Timeframe> = Self::LIVE_TFS
            .into_iter()
            .filter(|&tf| !Self::has_evolved_model(tf))
            .collect();
        if !missing.is_empty() {
            let mut conn = DbConnection::open(&DbConfig::new(Self::DB_PATH))
                .map_err(|e| format!("DB open error: {}", e))?;
            let downloader = DownloaderService::new(Self::SYMBOL)
                .map_err(|e| format!("Downloader init error: {}", e))?;
            for tf in missing {
                Self::train_evolved_tf(&mut conn, &downloader, tf)?;
            }
        }
        LiveRunner::run_blocking_with_filter(Self::DB_PATH, &Self::LIVE_TFS, filter, server_id)
    }

    fn has_evolved_model(tf: Timeframe) -> bool {
        if !TreeBoostPersistence::exists(tf) {
            return false;
        }
        let meta_path = TreeBoostPersistence::meta_path(tf);
        let Ok(meta_str) = std::fs::read_to_string(&meta_path) else {
            return false;
        };
        let Ok(meta) = serde_json::from_str::<TreeBoostModelMeta>(&meta_str) else {
            return false;
        };
        if meta.secondary_model_config.is_some() {
            TreeBoostPersistence::secondary_model_path(tf).is_file()
        } else {
            true
        }
    }

    fn sync_tf(
        conn: &mut Connection,
        downloader: &DownloaderService,
        tf: Timeframe,
    ) -> Result<usize, String> {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            tokio::task::block_in_place(|| {
                handle.block_on(downloader.sync_timeframe(conn, tf, None))
            })
        } else {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("Failed to build tokio runtime: {}", e))?;
            rt.block_on(downloader.sync_timeframe(conn, tf, None))
        }
        .map_err(|e| format!("Sync error BTCUSDT [{}]: {}", tf, e))
    }

    fn train_evolved_tf(
        conn: &mut Connection,
        downloader: &DownloaderService,
        tf: Timeframe,
    ) -> Result<(), String> {
        let synced = Self::sync_tf(conn, downloader, tf)?;
        println!("[EVOLVE-LIVE] [{}] Synced {} new klines from Binance.", tf, synced);

        let klines = KlineRepository::load_all(conn, Self::SYMBOL, tf)
            .map_err(|e| format!("DB error loading BTCUSDT [{}]: {}", tf, e))?;
        if klines.len() < 100 {
            return Err(format!(
                "Insufficient klines for BTCUSDT [{}]: {} (min 100)",
                tf,
                klines.len()
            ));
        }

        let mut base_bt_cfg = BacktestConfig::default();
        base_bt_cfg.timeframe = Some(tf);
        base_bt_cfg.leverage = 20.0;
        base_bt_cfg.position_sizing = PositionSizing::PercentOfInitialCapital(0.10);
        base_bt_cfg.fitness_metric = FitnessMetric::CompositeAllianz;
        base_bt_cfg.allow_short = true;

        let groups = ModelGroupSpec::build_model_groups(tf);
        let candidates = EvolveCandidate::build_candidates(tf, &groups);
        println!(
            "=== EVOLVE-LIVE [{}] | Klines: {} | ModelGroups: {} | Candidates: {} ===",
            tf.as_db_str(),
            klines.len(),
            groups.len(),
            candidates.len()
        );

        let mut evaluated: Vec<EvaluatedCandidate> = Vec::with_capacity(candidates.len());

        for (group_idx, group) in groups.iter().enumerate() {
            let group_candidates: Vec<&EvolveCandidate> =
                candidates.iter().filter(|c| c.group_idx == group_idx).collect();
            if group_candidates.is_empty() {
                continue;
            }

            let purge_bars = group
                .model_cfg
                .horizon
                .max(group.secondary_model_cfg.as_ref().map_or(0, |s| s.horizon))
                + 2;
            let split = match tf {
                Timeframe::H1 => TrainTestSplit::split_chronological_with_warmup(
                    &klines,
                    0.70,
                    purge_bars,
                    H1FeatureMatrix::WARMUP_BARS + 20,
                )?,
                Timeframe::M15 => TrainTestSplit::split_chronological_with_warmup(
                    &klines,
                    0.70,
                    purge_bars,
                    M15FeatureMatrix::WARMUP_BARS + 80,
                )?,
                _ => TrainTestSplit::split_chronological(&klines, 0.70, purge_bars)?,
            };
            let tf_warmup = match tf {
                Timeframe::D1 => D1FeatureMatrix::WARMUP_BARS,
                Timeframe::H4 => H4FeatureMatrix::WARMUP_BARS,
                Timeframe::H1 => H1FeatureMatrix::WARMUP_BARS,
                Timeframe::M15 => M15FeatureMatrix::WARMUP_BARS,
                _ => 60,
            };
            let is_warmup_bars = if split.train_klines.len() >= tf_warmup + 2 {
                tf_warmup
            } else {
                0
            };

            let mut calib_bt_cfg = base_bt_cfg.clone();
            calib_bt_cfg.hedge_mode = true;

            let (model, opt_long, opt_short, best_fit, is_preds, oos_preds) =
                if let Some(ref sec_cfg) = group.secondary_model_cfg {
                    let (model_a, model_b, opt_long, opt_short, best_fit) =
                        ThresholdCalibrationHelper::calibrate_and_train_ensemble_oof(
                            &split.train_klines,
                            &group.model_cfg,
                            sec_cfg,
                            &calib_bt_cfg,
                            group.primary_weight,
                            || TreeBoostModel::new(group.model_cfg.clone()).with_timeframe(Some(tf)),
                            || TreeBoostModel::new(sec_cfg.clone()).with_timeframe(Some(tf)),
                        )?;
                    let w = group.primary_weight;
                    let is_a = model_a.predict_batch(&split.train_klines)?;
                    let is_b = model_b.predict_batch(&split.train_klines)?;
                    let oos_a = model_a.predict_batch(&split.test_warmup_klines)?;
                    let oos_b = model_b.predict_batch(&split.test_warmup_klines)?;
                    let is_preds: Vec<f64> = is_a
                        .iter()
                        .zip(is_b.iter())
                        .map(|(&a, &b)| w * a + (1.0 - w) * b)
                        .collect();
                    let oos_preds: Vec<f64> = oos_a
                        .iter()
                        .zip(oos_b.iter())
                        .map(|(&a, &b)| w * a + (1.0 - w) * b)
                        .collect();
                    (model_a, opt_long, opt_short, best_fit, is_preds, oos_preds)
                } else {
                    let (model, opt_long, opt_short, best_fit) =
                        ThresholdCalibrationHelper::calibrate_and_train_oof(
                            &split.train_klines,
                            &group.model_cfg,
                            &calib_bt_cfg,
                            || TreeBoostModel::new(group.model_cfg.clone()).with_timeframe(Some(tf)),
                        )?;
                    let is_preds = model.predict_batch(&split.train_klines)?;
                    let oos_preds = model.predict_batch(&split.test_warmup_klines)?;
                    (model, opt_long, opt_short, best_fit, is_preds, oos_preds)
                };

            let calibrated_model_cfg = model.config().clone();
            let mut strategy = TreeBoostStrategy::new(model);

            for cand in group_candidates {
                let hedge_mode = cand.hedge_cfg.enabled || cand.hedge_cfg.vol_target_pct.is_some();

                let mut cand_bt_cfg = base_bt_cfg.clone();
                cand_bt_cfg.hedge_mode = hedge_mode;
                if let Some(ps) = &cand.position_sizing {
                    cand_bt_cfg.position_sizing = ps.clone();
                }

                strategy.set_hedge_config(cand.hedge_cfg);
                strategy.set_cached_predictions(is_preds.clone());
                let is_res = BacktestEngine::new(cand_bt_cfg.clone()).run_with_warmup(
                    &mut strategy,
                    &split.train_klines,
                    is_warmup_bars,
                )?;

                let oos_res = if is_res.metrics.final_capital > 0.0 {
                    let mut oos_bt_cfg = cand_bt_cfg.clone();
                    oos_bt_cfg.initial_capital = is_res.metrics.final_capital;
                    strategy.set_hedge_config(cand.hedge_cfg);
                    strategy.set_cached_predictions(oos_preds.clone());
                    Some(BacktestEngine::new(oos_bt_cfg).run_with_warmup(
                        &mut strategy,
                        &split.test_warmup_klines,
                        split.warmup_bars,
                    )?)
                } else {
                    None
                };

                evaluated.push(EvaluatedCandidate::score(
                    tf,
                    cand,
                    &group.label,
                    &calibrated_model_cfg,
                    opt_long,
                    opt_short,
                    best_fit,
                    is_res,
                    oos_res,
                ));
            }
        }

        let baseline_snapshot = evaluated
            .iter()
            .find(|c| c.is_baseline)
            .map(EvolveReport::summarize_line);

        evaluated.sort_by(|a, b| {
            b.passes_gate
                .cmp(&a.passes_gate)
                .then_with(|| b.inst_score.total_cmp(&a.inst_score))
        });

        EvolveReport::print(tf, &evaluated, baseline_snapshot.as_deref());

        let winner = evaluated
            .iter()
            .find(|c| c.passes_gate)
            .or_else(|| evaluated.iter().find(|c| c.is_baseline))
            .or_else(|| evaluated.first())
            .ok_or_else(|| format!("No evolved candidates evaluated for [{}]", tf))?;

        let winning_group = &groups[winner.group_idx];
        println!(
            "[EVOLVE-LIVE] [{}] Winner: {} (group={}, inst_score={:.4}) | Retraining on 100% ({} klines)...",
            tf.as_db_str(),
            winner.label,
            winner.group_label,
            winner.inst_score,
            klines.len()
        );

        let mut primary_full = TreeBoostModel::new(winning_group.model_cfg.clone())
            .with_timeframe(Some(tf));
        primary_full.train(&klines)?;
        primary_full.set_thresholds(winner.opt_long, winner.opt_short);

        if let Some(ref sec_cfg) = winning_group.secondary_model_cfg {
            let mut secondary_full = TreeBoostModel::new(sec_cfg.clone())
                .with_timeframe(Some(tf));
            secondary_full.train(&klines)?;
            secondary_full.set_thresholds(winner.opt_long, winner.opt_short);
            TreeBoostPersistence::save_ensemble(
                tf,
                &primary_full,
                Some(&secondary_full),
                winning_group.primary_weight,
                &winner.hedge_cfg,
                winner.best_fit,
                &klines,
            )?;
        } else {
            TreeBoostPersistence::save(
                tf,
                &primary_full,
                &winner.hedge_cfg,
                winner.best_fit,
                &klines,
            )?;
        }

        println!(
            "[EVOLVE-LIVE] [{}] Saved evolved model (L>{:+.4}, S<{:+.4}, oof={:.4}).",
            tf.as_db_str(),
            winner.opt_long,
            winner.opt_short,
            winner.best_fit
        );
        Ok(())
    }
}
