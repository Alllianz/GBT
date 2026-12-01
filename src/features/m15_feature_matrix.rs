use rayon::prelude::*;
use crate::types::Kline;
use super::technical_indicators::TechnicalIndicators;

pub struct M15FeatureMatrix;

impl M15FeatureMatrix {
    pub const WARMUP_BARS: usize = 2900;
    pub const NUM_FEATURES: usize = 13;

    pub const FEATURE_NAMES: [&'static str; Self::NUM_FEATURES] = [
        "ret_96",
        "ret_288",
        "ret_480",
        "ema960_ratio",
        "ema2880_ratio",
        "ema_macro_spread",
        "rsi_1344_norm",
        "atr_1344_pct",
        "macro_range_96",
        "macro_body_96",
        "vol_ratio_1920",
        "ret_96_vol_norm",
        "vol_regime_ratio",
    ];

    pub fn num_features() -> usize {
        Self::NUM_FEATURES
    }

    pub fn build(klines: &[Kline]) -> (Vec<f64>, usize) {
        let n = klines.len();
        if n < Self::WARMUP_BARS {
            return (Vec::new(), 0);
        }

        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();
        let volumes: Vec<f64> = klines.iter().map(|k| k.volume).collect();

        let ((ema960, ema2880), (rsi1344, (atr224, (atr1344, ema_vol1920)))) = rayon::join(
            || {
                rayon::join(
                    || TechnicalIndicators::ema(&closes, 960),
                    || TechnicalIndicators::ema(&closes, 2880),
                )
            },
            || {
                rayon::join(
                    || TechnicalIndicators::rsi(&closes, 1344),
                    || {
                        rayon::join(
                            || TechnicalIndicators::atr(klines, 224),
                            || {
                                rayon::join(
                                    || TechnicalIndicators::atr(klines, 1344),
                                    || TechnicalIndicators::ema(&volumes, 1920),
                                )
                            },
                        )
                    },
                )
            },
        );

        let matrix: Vec<f64> = (0..n)
            .into_par_iter()
            .flat_map(|i| {
                let c = klines[i].close;

                let ret_96 = causal_return(klines, i, 96);
                let ret_288 = causal_return(klines, i, 288);
                let ret_480 = causal_return(klines, i, 480);

                let e960 = ema960[i];
                let e2880 = ema2880[i];

                let ema960_ratio = safe_ratio_diff(c, e960);
                let ema2880_ratio = safe_ratio_diff(c, e2880);
                let ema_macro_spread = safe_ratio_diff(e960, e2880);

                let rsi_raw = rsi1344[i];
                let rsi_1344_norm = if rsi_raw.is_finite() {
                    ((rsi_raw - 50.0) / 50.0).clamp(-1.0, 1.0)
                } else {
                    0.0
                };

                let atr_raw = atr1344[i];
                let atr_1344_pct = if c > 0.0 && c.is_finite() && atr_raw.is_finite() {
                    atr_raw / c
                } else {
                    0.0
                };

                let atr_224_raw = atr224[i];
                let atr_224_pct = if c > 0.0 && c.is_finite() && atr_224_raw.is_finite() {
                    atr_224_raw / c
                } else {
                    0.0
                };

                let (macro_range_96, macro_body_96, vol_ratio_1920) = if i >= 95 {
                    let window = &klines[i - 95..=i];
                    let max_h = window.iter().map(|k| k.high).fold(f64::NEG_INFINITY, f64::max);
                    let min_l = window.iter().map(|k| k.low).fold(f64::INFINITY, f64::min);
                    let range_pct = if c > 0.0 && c.is_finite() && max_h.is_finite() && min_l.is_finite() {
                        (max_h - min_l) / c
                    } else {
                        0.0
                    };

                    let macro_open = window[0].open;
                    let body_pct = if c > 0.0 && c.is_finite() && macro_open.is_finite() {
                        (c - macro_open) / c
                    } else {
                        0.0
                    };

                    let avg_vol_96 = window.iter().map(|k| k.volume).sum::<f64>() / 96.0;
                    let v_ema = ema_vol1920[i];
                    let v_ratio = if v_ema > 0.0 && v_ema.is_finite() && avg_vol_96.is_finite() {
                        (avg_vol_96 / v_ema).clamp(0.0, 10.0)
                    } else {
                        1.0
                    };

                    (range_pct, body_pct, v_ratio)
                } else {
                    (0.0, 0.0, 1.0)
                };

                let ret_96_vol_norm = if atr_1344_pct > 1e-8 && atr_1344_pct.is_finite() && ret_96.is_finite() {
                    (ret_96 / atr_1344_pct).clamp(-10.0, 10.0)
                } else {
                    0.0
                };
                let vol_regime_ratio =
                    if atr_1344_pct > 1e-8 && atr_1344_pct.is_finite() && atr_224_pct.is_finite() {
                        (atr_224_pct / atr_1344_pct).clamp(0.0, 10.0)
                    } else {
                        1.0
                    };

                [
                    ret_96,
                    ret_288,
                    ret_480,
                    ema960_ratio,
                    ema2880_ratio,
                    ema_macro_spread,
                    rsi_1344_norm,
                    atr_1344_pct,
                    macro_range_96,
                    macro_body_96,
                    vol_ratio_1920,
                    ret_96_vol_norm,
                    vol_regime_ratio,
                ]
            })
            .collect();

        (matrix, n)
    }

    pub fn extract_single_vector(history: &[Kline], idx: usize) -> Option<Vec<f64>> {
        if idx + 1 < Self::WARMUP_BARS || idx >= history.len() {
            return None;
        }

        let slice = &history[0..=idx];
        let (matrix, n) = Self::build(slice);
        if n == 0 {
            return None;
        }

        let f_dim = Self::num_features();
        let start = (n - 1) * f_dim;
        let end = start + f_dim;
        Some(matrix[start..end].to_vec())
    }
}

fn causal_return(klines: &[Kline], i: usize, lookback: usize) -> f64 {
    if i < lookback {
        return 0.0;
    }
    safe_ratio_diff(klines[i].close, klines[i - lookback].close)
}

fn safe_ratio_diff(num: f64, den: f64) -> f64 {
    if den > 0.0 && den.is_finite() && num.is_finite() {
        (num - den) / den
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generate_test_klines(n: usize) -> Vec<Kline> {
        let mut klines = Vec::with_capacity(n);
        let mut price = 100.0;
        for i in 0..n {
            let change = ((i as f64 * 0.07).sin() * 1.5) + ((i as f64 * 0.02).cos() * 0.6);
            let open = price;
            let close = (price + change).max(1.0);
            let high = open.max(close) + 0.5;
            let low = (open.min(close) - 0.5).max(0.5);
            let volume = 1000.0 + (i as f64 * 5.0) + ((i as f64 * 0.1).sin() * 200.0);
            klines.push(Kline {
                timestamp: (1600000000 + i * 900) as i64,
                open,
                high,
                low,
                close,
                volume,
            });
            price = close;
        }
        klines
    }

    #[test]
    fn test_warmup_and_dimensions() {
        assert_eq!(M15FeatureMatrix::WARMUP_BARS, 2900);
        assert_eq!(M15FeatureMatrix::NUM_FEATURES, 13);
        assert_eq!(M15FeatureMatrix::num_features(), 13);
        assert_eq!(M15FeatureMatrix::FEATURE_NAMES.len(), 13);
        assert_eq!(
            M15FeatureMatrix::FEATURE_NAMES,
            [
                "ret_96",
                "ret_288",
                "ret_480",
                "ema960_ratio",
                "ema2880_ratio",
                "ema_macro_spread",
                "rsi_1344_norm",
                "atr_1344_pct",
                "macro_range_96",
                "macro_body_96",
                "vol_ratio_1920",
                "ret_96_vol_norm",
                "vol_regime_ratio",
            ]
        );

        let klines_short = generate_test_klines(2899);
        let (mat, rows) = M15FeatureMatrix::build(&klines_short);
        assert!(mat.is_empty());
        assert_eq!(rows, 0);

        let klines = generate_test_klines(2940);
        assert!(M15FeatureMatrix::extract_single_vector(&klines, 2898).is_none());
        assert!(M15FeatureMatrix::extract_single_vector(&klines, 2899).is_some());
        assert!(M15FeatureMatrix::extract_single_vector(&klines, 2940).is_none());
    }

    #[test]
    fn test_causality_t_le_t_and_batch_consistency() {
        let klines_a = generate_test_klines(3000);
        let mut klines_b = klines_a.clone();
        for k in &mut klines_b[2921..] {
            k.open *= 5.0;
            k.high *= 8.0;
            k.low *= 0.2;
            k.close *= 6.0;
            k.volume *= 50.0;
        }

        let (mat_a, rows_a) = M15FeatureMatrix::build(&klines_a);
        let (mat_b, rows_b) = M15FeatureMatrix::build(&klines_b);
        assert_eq!(rows_a, 3000);
        assert_eq!(rows_b, 3000);
        let f_dim = M15FeatureMatrix::num_features();
        assert_eq!(mat_a.len(), 3000 * f_dim);

        for idx in 0..=2920 {
            for f in 0..f_dim {
                let va = mat_a[idx * f_dim + f];
                let vb = mat_b[idx * f_dim + f];
                assert!(
                    (va - vb).abs() < 1e-12,
                    "Future mutation leaked at idx {} feature {}: {} vs {}",
                    idx,
                    M15FeatureMatrix::FEATURE_NAMES[f],
                    va,
                    vb
                );
            }
        }

        for &idx in &[2899, 2910, 2920, 2999] {
            let single = M15FeatureMatrix::extract_single_vector(&klines_a, idx)
                .expect("expected valid feature vector");
            assert_eq!(single.len(), f_dim);
            let batch_row = &mat_a[idx * f_dim..(idx + 1) * f_dim];
            for f in 0..f_dim {
                assert!(
                    (single[f] - batch_row[f]).abs() < 1e-12,
                    "Single vs batch mismatch at idx {} feature {}",
                    idx,
                    f
                );
            }
        }

        let single_a_2920 = M15FeatureMatrix::extract_single_vector(&klines_a, 2920).unwrap();
        let single_b_2920 = M15FeatureMatrix::extract_single_vector(&klines_b, 2920).unwrap();
        assert_eq!(single_a_2920, single_b_2920);
    }

    #[test]
    fn test_all_features_finite_and_bounded() {
        let klines = generate_test_klines(2950);
        let (matrix, rows) = M15FeatureMatrix::build(&klines);
        assert_eq!(rows, 2950);
        let f_dim = M15FeatureMatrix::num_features();

        for idx in 0..rows {
            let row = &matrix[idx * f_dim..(idx + 1) * f_dim];
            for (f, &val) in row.iter().enumerate() {
                assert!(
                    val.is_finite(),
                    "Non-finite value at idx {} feature {}",
                    idx,
                    M15FeatureMatrix::FEATURE_NAMES[f]
                );
            }
            assert!((-1.0..=1.0).contains(&row[6]));
            assert!(row[7] >= 0.0);
            assert!((0.0..=10.0).contains(&row[10]));
            assert!((-10.0..=10.0).contains(&row[11]));
            assert!((0.0..=10.0).contains(&row[12]));
        }

        let zero_klines = vec![
            Kline {
                timestamp: 0,
                open: 0.0,
                high: 0.0,
                low: 0.0,
                close: 0.0,
                volume: 0.0,
            };
            2910
        ];
        let (z_mat, z_rows) = M15FeatureMatrix::build(&zero_klines);
        assert_eq!(z_rows, 2910);
        for (i, &val) in z_mat.iter().enumerate() {
            assert!(val.is_finite(), "Non-finite zero-kline feature at {}", i);
        }
    }

    #[test]
    fn test_macro_feature_formulas_exact() {
        let mut klines = vec![
            Kline {
                timestamp: 0,
                open: 100.0,
                high: 105.0,
                low: 95.0,
                close: 100.0,
                volume: 1000.0,
            };
            3060
        ];
        for (i, k) in klines.iter_mut().enumerate() {
            k.timestamp = (1600000000 + i * 900) as i64;
        }
        klines[2855].open = 98.0;
        klines[2870].high = 120.0;
        klines[2890].low = 90.0;
        klines[2950].open = 102.0;
        klines[2950].close = 110.0;
        for i in 2855..=2950 {
            klines[i].volume = 1_000_000.0;
        }
        klines[3046].close = 121.0;

        let vec2950 = M15FeatureMatrix::extract_single_vector(&klines, 2950).unwrap();
        let expected_ret96 = (110.0 - 100.0) / 100.0;
        let expected_ret288 = (110.0 - 100.0) / 100.0;
        let expected_ret480 = (110.0 - 100.0) / 100.0;
        let expected_macro_range = (120.0 - 90.0) / 110.0;
        let expected_macro_body = (110.0 - 98.0) / 110.0;

        assert!((vec2950[0] - expected_ret96).abs() < 1e-12);
        assert!((vec2950[1] - expected_ret288).abs() < 1e-12);
        assert!((vec2950[2] - expected_ret480).abs() < 1e-12);
        assert!((vec2950[6] - 1.0).abs() < 1e-12);
        assert!((vec2950[8] - expected_macro_range).abs() < 1e-12);
        assert!((vec2950[9] - expected_macro_body).abs() < 1e-12);
        assert!((vec2950[10] - 10.0).abs() < 1e-12);

        let vec3046 = M15FeatureMatrix::extract_single_vector(&klines, 3046).unwrap();
        let expected_ret96_3046 = (121.0 - 110.0) / 110.0;
        let expected_ret288_3046 = (121.0 - 100.0) / 100.0;
        let expected_ret480_3046 = (121.0 - 100.0) / 100.0;
        assert!((vec3046[0] - expected_ret96_3046).abs() < 1e-12);
        assert!((vec3046[1] - expected_ret288_3046).abs() < 1e-12);
        assert!((vec3046[2] - expected_ret480_3046).abs() < 1e-12);
    }
}
