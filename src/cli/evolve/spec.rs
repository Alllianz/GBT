use crate::models::ModelConfig;
use crate::types::Timeframe;

#[derive(Clone)]
pub struct ModelGroupSpec {
    pub label: String,
    pub model_cfg: ModelConfig,
    pub secondary_model_cfg: Option<ModelConfig>,
    pub primary_weight: f64,
}

impl ModelGroupSpec {
    pub fn parse_timeframe(tf_str: &str) -> Result<Timeframe, String> {
        let tf: Timeframe = tf_str.parse()?;
        match tf {
            Timeframe::D1 | Timeframe::H4 | Timeframe::H1 | Timeframe::M15 => Ok(tf),
            _ => Err(format!(
                "Unsupported timeframe '{}' for evolve-gbt (expected 1D, 4H, 1H or 15M)",
                tf_str
            )),
        }
    }

    fn build_cfg(
        tf: Timeframe,
        horizon: usize,
        num_trees: usize,
        max_depth: usize,
        learning_rate: f32,
        l2_regularization: f32,
    ) -> ModelConfig {
        let mut model_cfg = ModelConfig::for_timeframe(tf);
        model_cfg.horizon = horizon;
        model_cfg.num_trees = num_trees;
        model_cfg.max_depth = max_depth;
        model_cfg.learning_rate = learning_rate;
        model_cfg.l2_regularization = l2_regularization;
        model_cfg
    }

    fn single_group(
        label: &str,
        tf: Timeframe,
        horizon: usize,
        num_trees: usize,
        max_depth: usize,
        learning_rate: f32,
        l2_regularization: f32,
    ) -> Self {
        Self {
            label: label.to_string(),
            model_cfg: Self::build_cfg(tf, horizon, num_trees, max_depth, learning_rate, l2_regularization),
            secondary_model_cfg: None,
            primary_weight: 1.0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ensemble_group(
        label: &str,
        tf: Timeframe,
        p_h: usize,
        p_trees: usize,
        p_depth: usize,
        p_lr: f32,
        p_l2: f32,
        primary_weight: f64,
        s_h: usize,
        s_trees: usize,
        s_depth: usize,
        s_lr: f32,
        s_l2: f32,
    ) -> Self {
        Self {
            label: label.to_string(),
            model_cfg: Self::build_cfg(tf, p_h, p_trees, p_depth, p_lr, p_l2),
            secondary_model_cfg: Some(Self::build_cfg(tf, s_h, s_trees, s_depth, s_lr, s_l2)),
            primary_weight,
        }
    }

    pub fn build_model_groups(tf: Timeframe) -> Vec<Self> {
        match tf {
            Timeframe::D1 => vec![
                Self::single_group("D1_H3_T35_D2_L22", tf, 3, 35, 2, 0.018, 0.22),
                Self::single_group("D1_H5_T55_D3_L90", tf, 5, 55, 3, 0.028, 0.90),
                Self::single_group("D1_H4_T45_D4_L80", tf, 4, 45, 4, 0.025, 0.80),
                Self::single_group("D1_H4_T70_D4_L140", tf, 4, 70, 4, 0.022, 1.40),
                Self::single_group("D1_H4_T75_D4_L130", tf, 4, 75, 4, 0.022, 1.30),
                Self::single_group("D1_H4_T80_D4_L150", tf, 4, 80, 4, 0.022, 1.50),
                Self::single_group("D1_H4_T65_D4_L135", tf, 4, 65, 4, 0.021, 1.35),
            ],
            Timeframe::H4 => vec![
                Self::single_group("H4_M0_BASE", tf, 12, 35, 2, 0.020, 0.16),
            ],
            Timeframe::H1 => vec![Self::single_group("M0_H20_T35_D2_L16", tf, 20, 35, 2, 0.020, 0.16)],
            Timeframe::M15 => vec![
                Self::ensemble_group("E0_H32_H64_W50", tf, 32, 40, 2, 0.020, 0.25, 0.50, 64, 40, 2, 0.020, 0.25),
            ],
            _ => vec![Self::single_group("M0_BASE", tf, 12, 35, 2, 0.020, 0.16)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_model_groups_h1_and_h4() {
        let h4 = ModelGroupSpec::build_model_groups(Timeframe::H4);
        assert_eq!(h4.len(), 1);
        assert_eq!(h4[0].label, "H4_M0_BASE");
        assert_eq!(h4[0].model_cfg.horizon, 12);
        assert_eq!(h4[0].model_cfg.num_trees, 35);
        assert_eq!(h4[0].model_cfg.max_depth, 2);
        assert!((h4[0].model_cfg.learning_rate - 0.020).abs() < 1e-6);
        assert!((h4[0].model_cfg.l2_regularization - 0.16).abs() < 1e-6);
        assert!((h4[0].primary_weight - 1.0).abs() < 1e-12);
        assert!(h4[0].secondary_model_cfg.is_none());

        let h1 = ModelGroupSpec::build_model_groups(Timeframe::H1);
        assert_eq!(h1.len(), 1);
        assert_eq!(h1[0].label, "M0_H20_T35_D2_L16");
        assert_eq!(h1[0].model_cfg.horizon, 20);
        assert_eq!(h1[0].model_cfg.num_trees, 35);
        assert_eq!(h1[0].model_cfg.max_depth, 2);
        assert!((h1[0].model_cfg.learning_rate - 0.020).abs() < 1e-6);
        assert!((h1[0].model_cfg.l2_regularization - 0.16).abs() < 1e-6);
        assert!((h1[0].primary_weight - 1.0).abs() < 1e-12);
        assert!(h1[0].secondary_model_cfg.is_none());

        assert_eq!(ModelGroupSpec::parse_timeframe("15M"), Ok(Timeframe::M15));
        assert_eq!(ModelGroupSpec::parse_timeframe("15m"), Ok(Timeframe::M15));
        let m15 = ModelGroupSpec::build_model_groups(Timeframe::M15);
        assert_eq!(m15.len(), 1);
        let expected_m15 = [
            ("E0_H32_H64_W50", 32usize, 40usize, 2usize, 0.020f32, 0.25f32, 0.50f64, 64usize, 40usize, 2usize, 0.020f32, 0.25f32),
        ];
        for (spec, exp) in m15.iter().zip(expected_m15.iter()) {
            assert_eq!(spec.label, exp.0);
            assert_eq!(spec.model_cfg.horizon, exp.1);
            assert_eq!(spec.model_cfg.num_trees, exp.2);
            assert_eq!(spec.model_cfg.max_depth, exp.3);
            assert!((spec.model_cfg.learning_rate - exp.4).abs() < 1e-6);
            assert!((spec.model_cfg.l2_regularization - exp.5).abs() < 1e-6);
            assert!((spec.primary_weight - exp.6).abs() < 1e-12);
            let sec = spec.secondary_model_cfg.as_ref().unwrap();
            assert_eq!(sec.horizon, exp.7);
            assert_eq!(sec.num_trees, exp.8);
            assert_eq!(sec.max_depth, exp.9);
            assert!((sec.learning_rate - exp.10).abs() < 1e-6);
            assert!((sec.l2_regularization - exp.11).abs() < 1e-6);
        }

        assert_eq!(ModelGroupSpec::parse_timeframe("1D"), Ok(Timeframe::D1));
        assert_eq!(ModelGroupSpec::parse_timeframe("1d"), Ok(Timeframe::D1));
        let d1 = ModelGroupSpec::build_model_groups(Timeframe::D1);
        assert_eq!(d1.len(), 7);
        assert_eq!(d1[0].label, "D1_H3_T35_D2_L22");
        assert_eq!(d1[1].label, "D1_H5_T55_D3_L90");
        assert_eq!(d1[2].label, "D1_H4_T45_D4_L80");
        assert_eq!(d1[3].label, "D1_H4_T70_D4_L140");
        assert_eq!(d1[4].label, "D1_H4_T75_D4_L130");
        assert_eq!(d1[5].label, "D1_H4_T80_D4_L150");
        assert_eq!(d1[6].label, "D1_H4_T65_D4_L135");
        assert_eq!(d1[0].model_cfg.horizon, 3);
        assert_eq!(d1[0].model_cfg.num_trees, 35);
        assert_eq!(d1[0].model_cfg.max_depth, 2);
        assert!((d1[0].model_cfg.learning_rate - 0.018).abs() < 1e-6);
        assert!((d1[0].model_cfg.l2_regularization - 0.22).abs() < 1e-6);
        assert_eq!(d1[1].model_cfg.horizon, 5);
        assert_eq!(d1[1].model_cfg.num_trees, 55);
        assert_eq!(d1[1].model_cfg.max_depth, 3);
        assert!((d1[1].model_cfg.learning_rate - 0.028).abs() < 1e-6);
        assert!((d1[1].model_cfg.l2_regularization - 0.90).abs() < 1e-6);
        assert_eq!(d1[2].model_cfg.horizon, 4);
        assert_eq!(d1[2].model_cfg.num_trees, 45);
        assert_eq!(d1[2].model_cfg.max_depth, 4);
        assert!((d1[2].model_cfg.learning_rate - 0.025).abs() < 1e-6);
        assert!((d1[2].model_cfg.l2_regularization - 0.80).abs() < 1e-6);
        assert_eq!(d1[3].model_cfg.horizon, 4);
        assert_eq!(d1[3].model_cfg.num_trees, 70);
        assert_eq!(d1[3].model_cfg.max_depth, 4);
        assert!((d1[3].model_cfg.learning_rate - 0.022).abs() < 1e-6);
        assert!((d1[3].model_cfg.l2_regularization - 1.40).abs() < 1e-6);
        assert_eq!(d1[4].model_cfg.horizon, 4);
        assert_eq!(d1[4].model_cfg.num_trees, 75);
        assert_eq!(d1[4].model_cfg.max_depth, 4);
        assert!((d1[4].model_cfg.learning_rate - 0.022).abs() < 1e-6);
        assert!((d1[4].model_cfg.l2_regularization - 1.30).abs() < 1e-6);
        assert_eq!(d1[5].model_cfg.horizon, 4);
        assert_eq!(d1[5].model_cfg.num_trees, 80);
        assert_eq!(d1[5].model_cfg.max_depth, 4);
        assert!((d1[5].model_cfg.learning_rate - 0.022).abs() < 1e-6);
        assert!((d1[5].model_cfg.l2_regularization - 1.50).abs() < 1e-6);
        assert_eq!(d1[6].model_cfg.horizon, 4);
        assert_eq!(d1[6].model_cfg.num_trees, 65);
        assert_eq!(d1[6].model_cfg.max_depth, 4);
        assert!((d1[6].model_cfg.learning_rate - 0.021).abs() < 1e-6);
        assert!((d1[6].model_cfg.l2_regularization - 1.35).abs() < 1e-6);

        let mut labels = std::collections::HashSet::new();
        for spec in &d1 {
            assert!(labels.insert(spec.label.clone()));
            assert!(spec.secondary_model_cfg.is_none());
            assert!((spec.primary_weight - 1.0).abs() < 1e-12);
        }
    }
}
