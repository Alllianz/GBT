use crate::cli::InputReader;
use crate::live::BingxClient;
use super::network::NetworkMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeSide {
    Long,
    Short,
}

impl TradeSide {
    pub fn parse(input: &str) -> Result<Self, String> {
        match input.trim().to_ascii_uppercase().as_str() {
            "LONG" | "L" | "BUY" => Ok(Self::Long),
            "SHORT" | "S" | "SELL" => Ok(Self::Short),
            other => Err(format!("Lado inválido '{}'. Usa LONG o SHORT.", other)),
        }
    }

    pub fn entry_order_side(self) -> &'static str {
        match self {
            Self::Long => "BUY",
            Self::Short => "SELL",
        }
    }

    pub fn close_order_side(self) -> &'static str {
        match self {
            Self::Long => "SELL",
            Self::Short => "BUY",
        }
    }

    pub fn position_side_str(self) -> &'static str {
        match self {
            Self::Long => "LONG",
            Self::Short => "SHORT",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizingInput {
    Qty(f64),
    NotionalUsdt(f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TriggerSpec {
    Price(f64),
    Percent(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderSummary {
    pub mode: NetworkMode,
    pub action_label: String,
    pub symbol: String,
    pub side: String,
    pub qty: f64,
    pub notional: f64,
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
}

pub fn parse_positive_finite(input: &str, field_name: &str) -> Result<f64, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(format!("{} no puede estar vacío.", field_name));
    }
    let val = trimmed
        .parse::<f64>()
        .map_err(|_| format!("{} inválido: '{}'.", field_name, trimmed))?;
    if !val.is_finite() || val <= 0.0 {
        return Err(format!("{} debe ser un número finito > 0.", field_name));
    }
    Ok(val)
}

pub fn parse_leverage(input: &str) -> Result<u32, String> {
    let trimmed = input.trim();
    let val = trimmed
        .parse::<u32>()
        .map_err(|_| format!("Apalancamiento inválido: '{}'.", trimmed))?;
    if val == 0 {
        return Err("El apalancamiento debe ser >= 1.".to_string());
    }
    Ok(val)
}

pub fn compute_rounded_qty(
    sizing: SizingInput,
    mark_price: f64,
    qty_precision: usize,
) -> Result<(f64, f64), String> {
    if !mark_price.is_finite() || mark_price <= 0.0 {
        return Err("Precio de referencia inválido (debe ser finito > 0).".to_string());
    }
    let raw_qty = match sizing {
        SizingInput::Qty(q) => {
            if !q.is_finite() || q <= 0.0 {
                return Err("La cantidad debe ser finita > 0.".to_string());
            }
            q
        }
        SizingInput::NotionalUsdt(n) => {
            if !n.is_finite() || n <= 0.0 {
                return Err("El notional USDT debe ser finito > 0.".to_string());
            }
            n / mark_price
        }
    };
    let qty_str = BingxClient::format_qty(raw_qty, qty_precision);
    let rounded_qty = qty_str
        .parse::<f64>()
        .map_err(|_| "Error redondeando cantidad.".to_string())?;
    if !rounded_qty.is_finite() || rounded_qty <= 0.0 {
        return Err(format!(
            "La cantidad redondeada ({}) es menor al mínimo permitido para {} decimales.",
            qty_str, qty_precision
        ));
    }
    let notional = rounded_qty * mark_price;
    Ok((rounded_qty, notional))
}

pub fn parse_trigger_spec(input: &str, field_name: &str) -> Result<Option<TriggerSpec>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    if let Some(pct_str) = trimmed.strip_suffix('%') {
        let pct = parse_positive_finite(pct_str, field_name)?;
        return Ok(Some(TriggerSpec::Percent(pct)));
    }
    let price = parse_positive_finite(trimmed, field_name)?;
    Ok(Some(TriggerSpec::Price(price)))
}

pub fn resolve_sl_price(
    spec: TriggerSpec,
    side: TradeSide,
    ref_price: f64,
    price_precision: usize,
) -> Result<f64, String> {
    if !ref_price.is_finite() || ref_price <= 0.0 {
        return Err("Precio de referencia inválido.".to_string());
    }
    let raw = match spec {
        TriggerSpec::Price(p) => p,
        TriggerSpec::Percent(pct) => match side {
            TradeSide::Long => ref_price * (1.0 - pct / 100.0),
            TradeSide::Short => ref_price * (1.0 + pct / 100.0),
        },
    };
    if !raw.is_finite() || raw <= 0.0 {
        return Err("Stop Loss debe ser finito > 0.".to_string());
    }
    let rounded = BingxClient::format_tp_sl_price_with_precision(raw, price_precision)
        .parse::<f64>()
        .map_err(|_| "Error redondeando Stop Loss.".to_string())?;
    if !rounded.is_finite() || rounded <= 0.0 {
        return Err("Stop Loss redondeado debe ser > 0.".to_string());
    }
    match side {
        TradeSide::Long if rounded >= ref_price => Err(format!(
            "Stop Loss ({}) debe ser menor al precio actual ({}) para LONG.",
            rounded, ref_price
        )),
        TradeSide::Short if rounded <= ref_price => Err(format!(
            "Stop Loss ({}) debe ser mayor al precio actual ({}) para SHORT.",
            rounded, ref_price
        )),
        _ => Ok(rounded),
    }
}

pub fn resolve_tp_price(
    spec: TriggerSpec,
    side: TradeSide,
    ref_price: f64,
    price_precision: usize,
) -> Result<f64, String> {
    if !ref_price.is_finite() || ref_price <= 0.0 {
        return Err("Precio de referencia inválido.".to_string());
    }
    let raw = match spec {
        TriggerSpec::Price(p) => p,
        TriggerSpec::Percent(pct) => match side {
            TradeSide::Long => ref_price * (1.0 + pct / 100.0),
            TradeSide::Short => ref_price * (1.0 - pct / 100.0),
        },
    };
    if !raw.is_finite() || raw <= 0.0 {
        return Err("Take Profit debe ser finito > 0.".to_string());
    }
    let rounded = BingxClient::format_tp_sl_price_with_precision(raw, price_precision)
        .parse::<f64>()
        .map_err(|_| "Error redondeando Take Profit.".to_string())?;
    if !rounded.is_finite() || rounded <= 0.0 {
        return Err("Take Profit redondeado debe ser > 0.".to_string());
    }
    match side {
        TradeSide::Long if rounded <= ref_price => Err(format!(
            "Take Profit ({}) debe ser mayor al precio actual ({}) para LONG.",
            rounded, ref_price
        )),
        TradeSide::Short if rounded >= ref_price => Err(format!(
            "Take Profit ({}) debe ser menor al precio actual ({}) para SHORT.",
            rounded, ref_price
        )),
        _ => Ok(rounded),
    }
}

pub fn is_confirmed(mode: NetworkMode, input: &str) -> bool {
    let trimmed = input.trim();
    match mode {
        NetworkMode::Mainnet => trimmed == "CONFIRMAR",
        NetworkMode::Vst => trimmed.eq_ignore_ascii_case("s"),
    }
}

pub fn format_order_summary(summary: &OrderSummary) -> String {
    let sl_str = summary
        .stop_loss
        .map(|v| format!("{:.4}", v))
        .unwrap_or_else(|| "Ninguno".to_string());
    let tp_str = summary
        .take_profit
        .map(|v| format!("{:.4}", v))
        .unwrap_or_else(|| "Ninguno".to_string());
    format!(
        "--- RESUMEN DE ORDEN ({}) ---\n  Acción  : {}\n  Símbolo : {}\n  Lado    : {}\n  Qty     : {}\n  Notional: {:.2} USDT\n  SL      : {}\n  TP      : {}",
        summary.mode.label(),
        summary.action_label,
        summary.symbol,
        summary.side,
        summary.qty,
        summary.notional,
        sl_str,
        tp_str
    )
}

pub fn prompt_confirmation(mode: NetworkMode) -> bool {
    match mode {
        NetworkMode::Mainnet => {
            print!("\x1b[1;31m[MAINNET - DINERO REAL] Escribe CONFIRMAR para ejecutar: \x1b[0m");
        }
        NetworkMode::Vst => {
            print!("[VST DEMO] ¿Confirmar ejecución? (s/n): ");
        }
    }
    let line = InputReader::read_line();
    is_confirmed(mode, &line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_side_and_positive_finite() {
        assert_eq!(TradeSide::parse("long"), Ok(TradeSide::Long));
        assert_eq!(TradeSide::parse("BUY"), Ok(TradeSide::Long));
        assert_eq!(TradeSide::parse("short"), Ok(TradeSide::Short));
        assert_eq!(TradeSide::parse("sell"), Ok(TradeSide::Short));
        assert!(TradeSide::parse("invalid").is_err());

        assert_eq!(parse_positive_finite("12.5", "Qty"), Ok(12.5));
        assert!(parse_positive_finite("0", "Qty").is_err());
        assert!(parse_positive_finite("-5", "Qty").is_err());
        assert!(parse_positive_finite("NaN", "Qty").is_err());
        assert!(parse_positive_finite("inf", "Qty").is_err());
        assert!(parse_positive_finite("", "Qty").is_err());
        assert!(parse_leverage("0").is_err());
        assert_eq!(parse_leverage("20"), Ok(20));
    }

    #[test]
    fn test_compute_rounded_qty_from_notional_and_qty() {
        let (qty, notional) =
            compute_rounded_qty(SizingInput::NotionalUsdt(1000.0), 80_000.0, 4).unwrap();
        assert!((qty - 0.0125).abs() < 1e-12);
        assert!((notional - 1000.0).abs() < 1e-9);

        let (qty2, _) = compute_rounded_qty(SizingInput::Qty(0.01239), 80_000.0, 3).unwrap();
        assert!((qty2 - 0.012).abs() < 1e-12);

        assert!(compute_rounded_qty(SizingInput::NotionalUsdt(1.0), 80_000.0, 4).is_err());
    }

    #[test]
    fn test_parse_trigger_spec_and_sl_tp_side_validation() {
        assert_eq!(parse_trigger_spec("", "SL"), Ok(None));
        assert_eq!(
            parse_trigger_spec("2.5%", "SL"),
            Ok(Some(TriggerSpec::Percent(2.5)))
        );
        assert_eq!(
            parse_trigger_spec("95000", "SL"),
            Ok(Some(TriggerSpec::Price(95000.0)))
        );
        assert!(parse_trigger_spec("-2%", "SL").is_err());

        let ref_px = 100_000.0;
        let sl_long = resolve_sl_price(TriggerSpec::Percent(2.0), TradeSide::Long, ref_px, 1).unwrap();
        assert!((sl_long - 98_000.0).abs() < 1e-9);
        let tp_long = resolve_tp_price(TriggerSpec::Percent(4.0), TradeSide::Long, ref_px, 1).unwrap();
        assert!((tp_long - 104_000.0).abs() < 1e-9);

        assert!(resolve_sl_price(TriggerSpec::Price(101_000.0), TradeSide::Long, ref_px, 1).is_err());
        assert!(resolve_sl_price(TriggerSpec::Price(100_000.0), TradeSide::Long, ref_px, 1).is_err());
        assert!(resolve_tp_price(TriggerSpec::Price(99_000.0), TradeSide::Long, ref_px, 1).is_err());

        let sl_short = resolve_sl_price(TriggerSpec::Percent(2.0), TradeSide::Short, ref_px, 1).unwrap();
        assert!((sl_short - 102_000.0).abs() < 1e-9);
        let tp_short = resolve_tp_price(TriggerSpec::Percent(4.0), TradeSide::Short, ref_px, 1).unwrap();
        assert!((tp_short - 96_000.0).abs() < 1e-9);

        assert!(resolve_sl_price(TriggerSpec::Price(99_000.0), TradeSide::Short, ref_px, 1).is_err());
        assert!(resolve_tp_price(TriggerSpec::Price(101_000.0), TradeSide::Short, ref_px, 1).is_err());
        assert!(resolve_sl_price(TriggerSpec::Percent(100.0), TradeSide::Long, ref_px, 1).is_err());
    }

    #[test]
    fn test_confirmation_logic() {
        assert!(is_confirmed(NetworkMode::Mainnet, "CONFIRMAR"));
        assert!(is_confirmed(NetworkMode::Mainnet, "  CONFIRMAR  "));
        assert!(!is_confirmed(NetworkMode::Mainnet, "confirmar"));
        assert!(!is_confirmed(NetworkMode::Mainnet, "s"));
        assert!(!is_confirmed(NetworkMode::Mainnet, ""));

        assert!(is_confirmed(NetworkMode::Vst, "s"));
        assert!(is_confirmed(NetworkMode::Vst, "S"));
        assert!(!is_confirmed(NetworkMode::Vst, "n"));
        assert!(!is_confirmed(NetworkMode::Vst, ""));
    }

    #[test]
    fn test_format_order_summary_contains_required_fields() {
        let summary = OrderSummary {
            mode: NetworkMode::Mainnet,
            action_label: "ABRIR MARKET".to_string(),
            symbol: "BTC-USDT".to_string(),
            side: "BUY / LONG".to_string(),
            qty: 0.01,
            notional: 900.0,
            stop_loss: Some(88000.0),
            take_profit: Some(95000.0),
        };
        let txt = format_order_summary(&summary);
        assert!(txt.contains("BTC-USDT"));
        assert!(txt.contains("BUY / LONG"));
        assert!(txt.contains("0.01"));
        assert!(txt.contains("900.00"));
        assert!(txt.contains("88000"));
        assert!(txt.contains("95000"));
    }
}
