use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use crate::types::{Kline, Timeframe};
use super::model_config::ModelConfig;
use super::treeboost_hedge_config::TreeBoostHedgeConfig;
use super::treeboost_model::TreeBoostModel;

fn default_primary_weight() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreeBoostModelMeta {
    pub timeframe: Timeframe,
    pub model_config: ModelConfig,
    #[serde(default)]
    pub secondary_model_config: Option<ModelConfig>,
    #[serde(default = "default_primary_weight")]
    pub primary_weight: f64,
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

    pub fn secondary_model_path(tf: Timeframe) -> PathBuf {
        Self::secondary_model_path_in_dir(Path::new(Self::MODELS_DIR), tf)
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

    pub fn save_ensemble(
        tf: Timeframe,
        primary: &TreeBoostModel,
        secondary: Option<&TreeBoostModel>,
        primary_weight: f64,
        hedge_cfg: &TreeBoostHedgeConfig,
        oof_fit: f64,
        klines: &[Kline],
    ) -> Result<(), String> {
        Self::save_ensemble_in_dir(
            Path::new(Self::MODELS_DIR),
            tf,
            primary,
            secondary,
            primary_weight,
            hedge_cfg,
            oof_fit,
            klines,
        )
    }

    pub fn load(tf: Timeframe) -> Result<(TreeBoostModel, TreeBoostModelMeta), String> {
        Self::load_from_dir(Path::new(Self::MODELS_DIR), tf)
    }

    pub fn load_with_ensemble(
        tf: Timeframe,
    ) -> Result<(TreeBoostModel, Option<TreeBoostModel>, TreeBoostModelMeta), String> {
        Self::load_with_ensemble_from_dir(Path::new(Self::MODELS_DIR), tf)
    }

    fn model_path_in_dir(dir: &Path, tf: Timeframe) -> PathBuf {
        dir.join(format!("{}_model.rkyv", tf.as_db_str()))
    }

    pub fn secondary_model_path_in_dir(dir: &Path, tf: Timeframe) -> PathBuf {
        dir.join(format!("{}_secondary_model.rkyv", tf.as_db_str()))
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
        Self::save_ensemble_in_dir(dir, tf, model, None, 1.0, hedge_cfg, oof_fit, klines)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_ensemble_in_dir(
        dir: &Path,
        tf: Timeframe,
        primary: &TreeBoostModel,
        secondary: Option<&TreeBoostModel>,
        primary_weight: f64,
        hedge_cfg: &TreeBoostHedgeConfig,
        oof_fit: f64,
        klines: &[Kline],
    ) -> Result<(), String> {
        if !primary.is_trained() {
            return Err("No se puede persistir un TreeBoostModel sin entrenar".to_string());
        }
        if let Some(sec) = secondary {
            if !sec.is_trained() {
                return Err("No se puede persistir un TreeBoostModel secundario sin entrenar".to_string());
            }
        }
        if !primary_weight.is_finite() || !(0.0..=1.0).contains(&primary_weight) {
            return Err(format!("primary_weight inválido para persistencia: {}", primary_weight));
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Error creando directorio {:?}: {}", dir, e))?;

        let model_path = Self::model_path_in_dir(dir, tf);
        let sec_path = Self::secondary_model_path_in_dir(dir, tf);
        let meta_path = Self::meta_path_in_dir(dir, tf);

        primary.save_model(&model_path)?;
        if let Some(sec) = secondary {
            sec.save_model(&sec_path)?;
        } else if sec_path.exists() {
            let _ = std::fs::remove_file(&sec_path);
        }

        let cfg = primary.config();
        let meta = TreeBoostModelMeta {
            timeframe: tf,
            model_config: cfg.clone(),
            secondary_model_config: secondary.map(|s| s.config().clone()),
            primary_weight: if secondary.is_some() { primary_weight } else { 1.0 },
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

    pub fn load_with_ensemble_from_dir(
        dir: &Path,
        tf: Timeframe,
    ) -> Result<(TreeBoostModel, Option<TreeBoostModel>, TreeBoostModelMeta), String> {
        let (primary, meta) = Self::load_from_dir(dir, tf)?;
        let secondary = match meta.secondary_model_config.as_ref() {
            Some(sec_cfg) => {
                let sec_path = Self::secondary_model_path_in_dir(dir, tf);
                let sec = TreeBoostModel::load_from_path(
                    &sec_path,
                    sec_cfg.clone(),
                    meta.long_threshold,
                    meta.short_threshold,
                )?
                .with_timeframe(Some(meta.timeframe));
                Some(sec)
            }
            None => None,
        };
        Ok((primary, secondary, meta))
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

    #[test]
    fn test_treeboost_persistence_ensemble_roundtrip_and_backward_compat() {
        let dir = std::env::temp_dir().join("gbt_test_persistence_ensemble_dir");
        let _ = std::fs::remove_dir_all(&dir);

        let mut p_cfg = ModelConfig::for_timeframe(Timeframe::H4);
        p_cfg.horizon = 12;
        p_cfg.set_thresholds(0.0025, -0.0025);
        let mut s_cfg = ModelConfig::for_timeframe(Timeframe::H4);
        s_cfg.horizon = 18;
        s_cfg.set_thresholds(0.0025, -0.0025);

        let mut primary = TreeBoostModel::new(p_cfg).with_timeframe(Some(Timeframe::H4));
        let mut secondary = TreeBoostModel::new(s_cfg).with_timeframe(Some(Timeframe::H4));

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

        primary.train(&klines).unwrap();
        secondary.train(&klines).unwrap();
        let orig_p = primary.predict_batch(&klines).unwrap();
        let orig_s = secondary.predict_batch(&klines).unwrap();
        let hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::H4), true);

        TreeBoostPersistence::save_ensemble_in_dir(
            &dir,
            Timeframe::H4,
            &primary,
            Some(&secondary),
            0.50,
            &hedge_cfg,
            0.9123,
            &klines,
        )
        .unwrap();

        assert!(TreeBoostPersistence::secondary_model_path_in_dir(&dir, Timeframe::H4).is_file());
        assert!(dir.join("4H_secondary_model.rkyv").is_file());

        let (loaded_p, loaded_s_opt, meta) =
            TreeBoostPersistence::load_with_ensemble_from_dir(&dir, Timeframe::H4).unwrap();
        let loaded_s = loaded_s_opt.expect("secondary model should be loaded");

        assert!((meta.primary_weight - 0.50).abs() < 1e-12);
        assert!(meta.secondary_model_config.is_some());
        assert_eq!(meta.secondary_model_config.as_ref().unwrap().horizon, 18);

        let lp = loaded_p.predict_batch(&klines).unwrap();
        let ls = loaded_s.predict_batch(&klines).unwrap();
        for (a, b) in orig_p.iter().zip(lp.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
        for (a, b) in orig_s.iter().zip(ls.iter()) {
            assert!((a - b).abs() < 1e-6);
        }

        let meta_path = TreeBoostPersistence::meta_path_in_dir(&dir, Timeframe::H4);
        let raw_json = std::fs::read_to_string(&meta_path).unwrap();
        let mut val: serde_json::Value = serde_json::from_str(&raw_json).unwrap();
        let obj = val.as_object_mut().unwrap();
        obj.remove("secondary_model_config");
        obj.remove("primary_weight");
        std::fs::write(&meta_path, serde_json::to_string_pretty(&val).unwrap()).unwrap();

        let (_p2, s2, meta2) =
            TreeBoostPersistence::load_with_ensemble_from_dir(&dir, Timeframe::H4).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(s2.is_none());
        assert!(meta2.secondary_model_config.is_none());
        assert!((meta2.primary_weight - 1.0).abs() < 1e-12);
    }

    #[test]
    fn test_save_ensemble_in_dir_and_load_with_ensemble_from_dir_roundtrip() {
        let dir = std::env::temp_dir().join("gbt_test_persistence_ensemble_roundtrip_dir");
        let _ = std::fs::remove_dir_all(&dir);

        let mut p_cfg = ModelConfig::for_timeframe(Timeframe::H1);
        p_cfg.num_trees = 18;
        p_cfg.max_depth = 3;
        p_cfg.learning_rate = 0.06;
        p_cfg.horizon = 8;
        p_cfg.set_thresholds(0.0022, -0.0024);

        let mut s_cfg = ModelConfig::for_timeframe(Timeframe::H1);
        s_cfg.num_trees = 24;
        s_cfg.max_depth = 4;
        s_cfg.learning_rate = 0.04;
        s_cfg.horizon = 16;
        s_cfg.set_thresholds(0.0022, -0.0024);

        let mut primary = TreeBoostModel::new(p_cfg.clone()).with_timeframe(Some(Timeframe::H1));
        let mut secondary = TreeBoostModel::new(s_cfg.clone()).with_timeframe(Some(Timeframe::H1));

        let klines: Vec<Kline> = (0..800)
            .map(|i| {
                let p = 200.0 + (i as f64 * 0.12).cos() * 4.0;
                Kline {
                    timestamp: (i as i64 + 1) * 3600,
                    open: p,
                    high: p + 1.5,
                    low: p - 1.5,
                    close: p + 0.3,
                    volume: 1500.0 + (i as f64) * 3.0,
                }
            })
            .collect();

        primary.train(&klines).unwrap();
        secondary.train(&klines).unwrap();
        let hedge_cfg = TreeBoostHedgeConfig::for_timeframe(Some(Timeframe::H1), true);

        TreeBoostPersistence::save_ensemble_in_dir(
            &dir,
            Timeframe::H1,
            &primary,
            Some(&secondary),
            0.65,
            &hedge_cfg,
            1.45,
            &klines,
        )
        .unwrap();

        let (loaded_p, loaded_s_opt, meta) =
            TreeBoostPersistence::load_with_ensemble_from_dir(&dir, Timeframe::H1).unwrap();
        assert!(loaded_p.is_trained());
        assert!(loaded_s_opt.is_some());
        assert!((meta.primary_weight - 0.65).abs() < 1e-12);
        let loaded_sec_cfg = meta
            .secondary_model_config
            .as_ref()
            .expect("secondary_model_config should be present");
        assert_eq!(loaded_sec_cfg.num_trees, s_cfg.num_trees);
        assert_eq!(loaded_sec_cfg.max_depth, s_cfg.max_depth);
        assert!((loaded_sec_cfg.learning_rate - s_cfg.learning_rate).abs() < 1e-6);
        assert_eq!(loaded_sec_cfg.horizon, s_cfg.horizon);
        assert!((loaded_sec_cfg.long_threshold - s_cfg.long_threshold).abs() < 1e-12);
        assert!((loaded_sec_cfg.short_threshold - s_cfg.short_threshold).abs() < 1e-12);

        TreeBoostPersistence::save_ensemble_in_dir(
            &dir,
            Timeframe::H1,
            &primary,
            None,
            0.65,
            &hedge_cfg,
            1.10,
            &klines,
        )
        .unwrap();

        assert!(!TreeBoostPersistence::secondary_model_path_in_dir(&dir, Timeframe::H1).exists());
        let (_loaded_p2, loaded_s2_opt, meta2) =
            TreeBoostPersistence::load_with_ensemble_from_dir(&dir, Timeframe::H1).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(loaded_s2_opt.is_none());
        assert!(meta2.secondary_model_config.is_none());
        assert!((meta2.primary_weight - 1.0).abs() < 1e-12);
    }
}
