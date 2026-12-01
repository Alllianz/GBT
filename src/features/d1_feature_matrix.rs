use rayon::prelude::*;
use crate::types::Kline;
use super::technical_indicators::TechnicalIndicators;
use super::volatility::GarmanKlassVolatility;

pub struct D1FeatureMatrix;

impl D1FeatureMatrix {
    pub const WARMUP_BARS: usize = 105;

    pub const FEATURE_NAMES: [&'static str; 18] = [
        "ret_1",
        "ret_3",
        "ret_10",
        "ret_20",
        "ema10_ratio",
        "ema30_ratio",
        "ema100_ratio",
        "ema_cross_10_30",
        "ema_cross_30_100",
        "rsi_14_norm",
        "kaufman_er_20",
        "bb_zscore_20",
        "donchian_pos_20",
        "atr_14_pct",
        "vol_regime_ratio",
        "gk_vol_ratio",
        "ret_3_vol_norm",
        "vol_ratio_20",
    ];

    pub fn num_features() -> usize {
        Self::FEATURE_NAMES.len()
    }

    pub fn build(klines: &[Kline]) -> (Vec<f64>, usize) {
        let n = klines.len();
        if n < Self::WARMUP_BARS {
            return (Vec::new(), 0);
        }

        let closes: Vec<f64> = klines.iter().map(|k| k.close).collect();
        let volumes: Vec<f64> = klines.iter().map(|k| k.volume).collect();

        let (
            (ema10, (ema30, (ema100, rsi14))),
            (atr14, (atr60, (ema_vol20, gk14))),
        ) = rayon::join(
            || {
                rayon::join(
                    || TechnicalIndicators::ema(&closes, 10),
                    || {
                        rayon::join(
                            || TechnicalIndicators::ema(&closes, 30),
                            || {
                                rayon::join(
                                    || TechnicalIndicators::ema(&closes, 100),
                                    || TechnicalIndicators::rsi(&closes, 14),
                                )
                            },
                        )
                    },
                )
            },
            || {
                rayon::join(
                    || TechnicalIndicators::atr(klines, 14),
                    || {
                        rayon::join(
                            || TechnicalIndicators::atr(klines, 60),
                            || {
                                rayon::join(
                                    || TechnicalIndicators::ema(&volumes, 20),
                                    || GarmanKlassVolatility::calculate(klines, 14),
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
                let v = klines[i].volume;

                let ret_1 = causal_return(klines, i, 1);
                let ret_3 = causal_return(klines, i, 3);
                let ret_10 = causal_return(klines, i, 10);
                let ret_20 = causal_return(klines, i, 20);

                let e10 = ema10[i];
                let e30 = ema30[i];
                let e100 = ema100[i];

                let ema10_ratio = safe_ratio_diff(c, e10);
                let ema30_ratio = safe_ratio_diff(c, e30);
                let ema100_ratio = safe_ratio_diff(c, e100);
                let ema_cross_10_30 = safe_ratio_diff(e10, e30);
                let ema_cross_30_100 = safe_ratio_diff(e30, e100);

                let rsi_raw = rsi14[i];
                let rsi_14_norm = if rsi_raw.is_finite() {
                    ((rsi_raw - 50.0) / 50.0).clamp(-1.0, 1.0)
                } else {
                    0.0
                };

                let (kaufman_er_20, bb_zscore_20, donchian_pos_20) = if i >= 19 {
                    let window = &klines[(i - 19)..=i];
                    (
                        causal_kaufman_er(window),
                        causal_bb_zscore(window, c),
                        causal_donchian_pos(window, c),
                    )
                } else {
                    (0.0, 0.0, 0.5)
                };

                let atr14_raw = atr14[i];
                let atr_14_pct = if c > 0.0 && c.is_finite() && atr14_raw.is_finite() {
                    atr14_raw / c
                } else {
                    0.0
                };

                let atr60_raw = atr60[i];
                let atr_60_pct = if c > 0.0 && c.is_finite() && atr60_raw.is_finite() {
                    atr60_raw / c
                } else {
                    0.0
                };

                let vol_regime_ratio =
                    if atr_60_pct > 1e-8 && atr_60_pct.is_finite() && atr_14_pct.is_finite() {
                        (atr_14_pct / atr_60_pct).clamp(0.0, 10.0)
                    } else {
                        1.0
                    };

                let gk_raw = gk14[i];
                let gk_vol_ratio =
                    if atr_14_pct > 1e-8 && atr_14_pct.is_finite() && gk_raw.is_finite() {
                        (gk_raw / atr_14_pct).clamp(0.0, 10.0)
                    } else {
                        1.0
                    };

                let ret_3_vol_norm =
                    if atr_14_pct > 1e-8 && atr_14_pct.is_finite() && ret_3.is_finite() {
                        (ret_3 / atr_14_pct).clamp(-10.0, 10.0)
                    } else {
                        0.0
                    };

                let v_ema = ema_vol20[i];
                let vol_ratio_20 = if v_ema > 0.0 && v_ema.is_finite() && v.is_finite() && v >= 0.0
                {
                    (v / v_ema).clamp(0.0, 10.0)
                } else {
                    1.0
                };

                [
                    ret_1,
                    ret_3,
                    ret_10,
                    ret_20,
                    ema10_ratio,
                    ema30_ratio,
                    ema100_ratio,
                    ema_cross_10_30,
                    ema_cross_30_100,
                    rsi_14_norm,
                    kaufman_er_20,
                    bb_zscore_20,
                    donchian_pos_20,
                    atr_14_pct,
                    vol_regime_ratio,
                    gk_vol_ratio,
                    ret_3_vol_norm,
                    vol_ratio_20,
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

fn causal_kaufman_er(window: &[Kline]) -> f64 {
    if window.len() < 2 || !window.iter().all(|k| k.close.is_finite()) {
        return 0.0;
    }
    let net_change = (window[window.len() - 1].close - window[0].close).abs();
    let mut path_sum = 0.0;
    for pair in window.windows(2) {
        path_sum += (pair[1].close - pair[0].close).abs();
    }
    if !net_change.is_finite() || !path_sum.is_finite() || path_sum <= 0.0 {
        return 0.0;
    }
    (net_change / path_sum).clamp(0.0, 1.0)
}

fn causal_bb_zscore(window: &[Kline], current_close: f64) -> f64 {
    if window.len() < 2
        || !current_close.is_finite()
        || !window.iter().all(|k| k.close.is_finite() && k.close > 0.0)
    {
        return 0.0;
    }
    let n = window.len() as f64;
    let sma = window.iter().map(|k| k.close).sum::<f64>() / n;
    let var = window
        .iter()
        .map(|k| {
            let d = k.close - sma;
            d * d
        })
        .sum::<f64>()
        / n;
    let std = var.max(0.0).sqrt();
    if !std.is_finite() || std <= 1e-12 {
        return 0.0;
    }
    let z = (current_close - sma) / std;
    if z.is_finite() {
        z.clamp(-10.0, 10.0)
    } else {
        0.0
    }
}

fn causal_donchian_pos(window: &[Kline], current_close: f64) -> f64 {
    if window.is_empty()
        || !current_close.is_finite()
        || !window
            .iter()
            .all(|k| k.high.is_finite() && k.low.is_finite())
    {
        return 0.5;
    }
    let max_h = window
        .iter()
        .map(|k| k.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_l = window.iter().map(|k| k.low).fold(f64::INFINITY, f64::min);
    let range = max_h - min_l;
    if !max_h.is_finite() || !min_l.is_finite() || !range.is_finite() || range <= 1e-12 {
        return 0.5;
    }
    ((current_close - min_l) / range).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generate_test_klines(n: usize) -> Vec<Kline> {
        let mut klines = Vec::with_capacity(n);
        let mut price = 100.0;
        for i in 0..n {
            let change = ((i as f64 * 0.17).sin() * 2.5) + ((i as f64 * 0.05).cos() * 0.9);
            let open = price;
            let close = (price + change).max(1.0);
            let high = open.max(close) + 0.85;
            let low = (open.min(close) - 0.85).max(0.5);
            let volume = 1000.0 + (i as f64 * 12.0) + ((i as f64 * 0.25).sin() * 250.0);
            klines.push(Kline {
                timestamp: (1600000000 + i * 86400) as i64,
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
        assert_eq!(D1FeatureMatrix::WARMUP_BARS, 105);
        assert_eq!(D1FeatureMatrix::num_features(), 18);
        assert_eq!(D1FeatureMatrix::FEATURE_NAMES.len(), 18);
        assert_eq!(
            D1FeatureMatrix::FEATURE_NAMES,
            [
                "ret_1",
                "ret_3",
                "ret_10",
                "ret_20",
                "ema10_ratio",
                "ema30_ratio",
                "ema100_ratio",
                "ema_cross_10_30",
                "ema_cross_30_100",
                "rsi_14_norm",
                "kaufman_er_20",
                "bb_zscore_20",
                "donchian_pos_20",
                "atr_14_pct",
                "vol_regime_ratio",
                "gk_vol_ratio",
                "ret_3_vol_norm",
                "vol_ratio_20",
            ]
        );

        let klines_short = generate_test_klines(104);
        let (mat, rows) = D1FeatureMatrix::build(&klines_short);
        assert!(mat.is_empty());
        assert_eq!(rows, 0);

        let klines = generate_test_klines(140);
        assert!(D1FeatureMatrix::extract_single_vector(&klines, 103).is_none());
        assert!(D1FeatureMatrix::extract_single_vector(&klines, 104).is_some());
        assert!(D1FeatureMatrix::extract_single_vector(&klines, 140).is_none());
    }

    #[test]
    fn test_causality_t_le_t_and_batch_consistency() {
        let klines_a = generate_test_klines(180);
        let mut klines_b = klines_a.clone();
        for k in &mut klines_b[121..] {
            k.open *= 5.0;
            k.high *= 8.0;
            k.low *= 0.2;
            k.close *= 6.0;
            k.volume *= 50.0;
        }

        let (mat_a, rows_a) = D1FeatureMatrix::build(&klines_a);
        let (mat_b, rows_b) = D1FeatureMatrix::build(&klines_b);
        assert_eq!(rows_a, 180);
        assert_eq!(rows_b, 180);
        let f_dim = D1FeatureMatrix::num_features();
        assert_eq!(mat_a.len(), 180 * f_dim);

        for idx in 0..=120 {
            for f in 0..f_dim {
                let va = mat_a[idx * f_dim + f];
                let vb = mat_b[idx * f_dim + f];
                assert!(
                    (va - vb).abs() < 1e-12,
                    "Future mutation leaked at idx {} feature {}: {} vs {}",
                    idx,
                    D1FeatureMatrix::FEATURE_NAMES[f],
                    va,
                    vb
                );
            }
        }

        for &idx in &[104, 110, 120, 179] {
            let single = D1FeatureMatrix::extract_single_vector(&klines_a, idx)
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

        let single_a_120 = D1FeatureMatrix::extract_single_vector(&klines_a, 120).unwrap();
        let single_b_120 = D1FeatureMatrix::extract_single_vector(&klines_b, 120).unwrap();
        assert_eq!(single_a_120, single_b_120);
    }

    #[test]
    fn test_all_features_finite_and_bounded() {
        let klines = generate_test_klines(170);
        let (matrix, rows) = D1FeatureMatrix::build(&klines);
        assert_eq!(rows, 170);
        let f_dim = D1FeatureMatrix::num_features();

        for idx in 0..rows {
            let row = &matrix[idx * f_dim..(idx + 1) * f_dim];
            for (f, &val) in row.iter().enumerate() {
                assert!(
                    val.is_finite(),
                    "Non-finite value at idx {} feature {}",
                    idx,
                    D1FeatureMatrix::FEATURE_NAMES[f]
                );
            }
            assert!((-1.0..=1.0).contains(&row[9]));
            assert!((0.0..=1.0).contains(&row[10]));
            assert!((-10.0..=10.0).contains(&row[11]));
            assert!((0.0..=1.0).contains(&row[12]));
            assert!(row[13] >= 0.0);
            assert!((0.0..=10.0).contains(&row[14]));
            assert!((0.0..=10.0).contains(&row[15]));
            assert!((-10.0..=10.0).contains(&row[16]));
            assert!((0.0..=10.0).contains(&row[17]));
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
            120
        ];
        let (z_mat, z_rows) = D1FeatureMatrix::build(&zero_klines);
        assert_eq!(z_rows, 120);
        for (i, &val) in z_mat.iter().enumerate() {
            assert!(val.is_finite(), "Non-finite zero-kline feature at {}", i);
        }
    }

    #[test]
    fn test_exact_d1_feature_formulas() {
        let mut klines = vec![
            Kline {
                timestamp: 0,
                open: 100.0,
                high: 105.0,
                low: 95.0,
                close: 100.0,
                volume: 1000.0,
            };
            120
        ];
        for (i, k) in klines.iter_mut().enumerate() {
            k.timestamp = (1600000000 + i * 86400) as i64;
        }
        for i in 91..=110 {
            let c = 100.0 + (i - 90) as f64;
            klines[i].open = c - 0.5;
            klines[i].close = c;
            klines[i].high = c + 2.0;
            klines[i].low = c - 2.0;
            klines[i].volume = if i == 110 { 1_000_000.0 } else { 1000.0 };
        }

        let v110 = D1FeatureMatrix::extract_single_vector(&klines, 110).unwrap();
        assert!((v110[0] - (120.0 - 119.0) / 119.0).abs() < 1e-12);
        assert!((v110[1] - (120.0 - 117.0) / 117.0).abs() < 1e-12);
        assert!((v110[2] - (120.0 - 110.0) / 110.0).abs() < 1e-12);
        assert!((v110[3] - (120.0 - 100.0) / 100.0).abs() < 1e-12);
        assert!((v110[9] - 1.0).abs() < 1e-12);
        assert!((v110[10] - 1.0).abs() < 1e-12);
        assert!(v110[11] > 1.0);
        let expected_donchian = (120.0 - 99.0) / (122.0 - 99.0);
        assert!((v110[12] - expected_donchian).abs() < 1e-12);
        assert!(v110[15] > 0.0);
        assert!((v110[17] - 10.0).abs() < 1e-12);
    }
}
