use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use crate::types::{Kline, Timeframe};
use super::model_config::ModelConfig;
use super::treeboost_hedge_config::TreeBoostHedgeConfig;
use super::treeboost_model::TreeBoostModel;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeBoostModelMeta {
    pub timeframe: Timeframe,
    pub model_config: ModelConfig,
    pub hedge_config: TreeBoostHedgeConfig,
    pub long_threshold: f64,
    pub short_threshold: f64,
    pub oof_fitness: f64,
    pub klines_count: usize,
    pub last_kline_ts: i64,
    pub saved_at_utc: String,
}

pub struct TreeBoostPersistence;

impl TreeBoostPersistence {
    const MODELS_DIR: &'static str = "models";

    pub fn model_path(tf: Timeframe) -> PathBuf {
        Self::model_path_in_dir(Path::new(Self::MODELS_DIR), tf)
    }

    pub fn meta_path(tf: Timeframe) -> PathBuf {
        Self::meta_path_in_dir(Path::new(Self::MODELS_DIR), tf)
    }

    pub fn exists(tf: Timeframe) -> bool {
        Self::exists_in_dir(Path::new(Self::MODELS_DIR), tf)
    }

    pub fn save(
        tf: Timeframe,
        model: &TreeBoostModel,
        hedge_cfg: &TreeBoostHedgeConfig,
        oof_fit: f64,
        klines: &[Kline],
    ) -> Result<(), String> {
        Self::save_in_dir(Path::new(Self::MODELS_DIR), tf, model, hedge_cfg, oof_fit, klines)
    }

    pub fn load(tf: Timeframe) -> Result<(TreeBoostModel, TreeBoostModelMeta), String> {
        Self::load_from_dir(Path::new(Self::MODELS_DIR), tf)
    }

    fn model_path_in_dir(dir: &Path, tf: Timeframe) -> PathBuf {
        dir.join(format!("{}_model.rkyv", tf.as_db_str()))
    }

    fn meta_path_in_dir(dir: &Path, tf: Timeframe) -> PathBuf {
        dir.join(format!("{}_meta.json", tf.as_db_str()))
    }

    pub fn exists_in_dir(dir: &Path, tf: Timeframe) -> bool {
        Self::model_path_in_dir(dir, tf).is_file() && Self::meta_path_in_dir(dir, tf).is_file()
    }

    pub fn save_in_dir(
        dir: &Path,
        tf: Timeframe,
        model: &TreeBoostModel,
        hedge_cfg: &TreeBoostHedgeConfig,
        oof_fit: f64,
        klines: &[Kline],
    ) -> Result<(), String> {
        if !model.is_trained() {
            return Err("No se puede persistir un TreeBoostModel sin entrenar".to_string());
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Error creando directorio {:?}: {}", dir, e))?;

        let model_path = Self::model_path_in_dir(dir, tf);
        let meta_path = Self::meta_path_in_dir(dir, tf);

        model.save_model(&model_path)?;

        let cfg = model.config();
        let meta = TreeBoostModelMeta {
            timeframe: tf,
            model_config: cfg.clone(),
            hedge_config: *hedge_cfg,
            long_threshold: cfg.long_threshold,
            short_threshold: cfg.short_threshold,
            oof_fitness: oof_fit,
            klines_count: klines.len(),
            last_kline_ts: klines.last().map(|k| k.timestamp).unwrap_or(0),
            saved_at_utc: Utc::now().to_rfc3339(),
        };

        let json = serde_json::to_string_pretty(&meta)
            .map_err(|e| format!("Error serializando metadata TreeBoost: {}", e))?;
        std::fs::write(&meta_path, json)
            .map_err(|e| format!("Error escribiendo {:?}: {}", meta_path, e))?;

        Ok(())
    }

    pub fn load_from_dir(dir: &Path, tf: Timeframe) -> Result<(TreeBoostModel, TreeBoostModelMeta), String> {
        let model_path = Self::model_path_in_dir(dir, tf);
        let meta_path = Self::meta_path_in_dir(dir, tf);

        let meta_str = std::fs::read_to_string(&meta_path)
            .map_err(|e| format!("Error leyendo {:?}: {}", meta_path, e))?;
        let meta: TreeBoostModelMeta = serde_json::from_str(&meta_str)
            .map_err(|e| format!("Error deserializando {:?}: {}", meta_path, e))?;

        let model = TreeBoostModel::load_from_path(
            &model_path,
            meta.model_config.clone(),
            meta.long_threshold,
            meta.short_threshold,
        )?
        .with_timeframe(Some(meta.timeframe));

        Ok((model, meta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_treeboost_persistence_save_load_exists() {
        let dir = std::env::temp_dir().join("gbt_test_persistence_dir");
        let _ = std::fs::remove_dir_all(&dir);

        assert!(!TreeBoostPersistence::exists_in_dir(&dir, Timeframe::H4));

        let mut cfg = ModelConfig::for_timeframe(Timeframe::H4);
        cfg.horizon = 18;
        cfg.set_thresholds(0.0031, -0.0029);
        let mut model = TreeBoostModel::new(cfg).with_timeframe(Some(Timeframe::H4));

        let klines: Vec<Kline> = (0..260)
            .map(|i| {
                let p = 100.0 + (i as f64 * 0.15).sin() * 3.0;
                Kline {
                    timestamp: (i as i64 + 1) * 14400,
                    open: p,
                    high: p + 1.0,
                    low: p - 1.0,
                    close: p + 0.2,
                    volume: 1000.0 + (i as f64) * 5.0,
                }
            })
            .collect();

        model.train(&klines).unwrap();
        let orig_preds = model.predict_batch(&klines).unwrap();
        let hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::H4), true);

        TreeBoostPersistence::save_in_dir(&dir, Timeframe::H4, &model, &hedge_cfg, 1.2345, &klines)
            .unwrap();

        assert!(TreeBoostPersistence::exists_in_dir(&dir, Timeframe::H4));
        assert!(dir.join("4H_model.rkyv").is_file());
        assert!(dir.join("4H_meta.json").is_file());

        let (loaded_model, meta) = TreeBoostPersistence::load_from_dir(&dir, Timeframe::H4).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(meta.timeframe, Timeframe::H4);
        assert_eq!(meta.klines_count, 260);
        assert_eq!(meta.last_kline_ts, 260 * 14400);
        assert!((meta.oof_fitness - 1.2345).abs() < 1e-12);
        assert!((meta.long_threshold - 0.0031).abs() < 1e-12);
        assert!((meta.short_threshold - (-0.0029)).abs() < 1e-12);
        assert_eq!(meta.hedge_config, hedge_cfg);

        let loaded_preds = loaded_model.predict_batch(&klines).unwrap();
        assert_eq!(orig_preds.len(), loaded_preds.len());
        for (a, b) in orig_preds.iter().zip(loaded_preds.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
    }
}
