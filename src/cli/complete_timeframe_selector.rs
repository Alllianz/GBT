use crate::types::Timeframe;
use super::input_reader::InputReader;

pub struct CompleteTimeframeSelector;

impl CompleteTimeframeSelector {
    pub fn parse_selection(input: &str) -> Result<Vec<Timeframe>, String> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Ok(vec![Timeframe::D1, Timeframe::H4, Timeframe::H1]);
        }

        let upper = trimmed.to_ascii_uppercase();
        if matches!(upper.as_str(), "ALL" | "TODOS" | "*") {
            return Ok(vec![
                Timeframe::D1,
                Timeframe::H4,
                Timeframe::H1,
                Timeframe::M15,
                Timeframe::M5,
            ]);
        }

        let mut selected = Vec::new();
        for raw in trimmed.split(|c: char| c == ',' || c == '+' || c.is_whitespace()) {
            let token = raw.trim();
            if token.is_empty() {
                continue;
            }
            let tf = match token.to_ascii_lowercase().as_str() {
                "1" | "1d" | "d1" => Timeframe::D1,
                "2" | "4h" | "h4" => Timeframe::H4,
                "3" | "1h" | "h1" => Timeframe::H1,
                "4" | "15m" | "m15" => Timeframe::M15,
                "5" | "5m" | "m5" => Timeframe::M5,
                _ => {
                    return Err(format!(
                        "Selección de modelo inválida: '{}'. Opciones válidas: 1/1D, 2/4H, 3/1H, 4/15m, 5/5m, ALL o Enter.",
                        token
                    ));
                }
            };
            if !selected.contains(&tf) {
                selected.push(tf);
            }
        }

        if selected.is_empty() {
            return Err(
                "Selección vacía o inválida. Opciones válidas: 1/1D, 2/4H, 3/1H, 4/15m, 5/5m, ALL o Enter."
                    .to_string(),
            );
        }

        Ok(selected)
    }

    pub fn prompt() -> Vec<Timeframe> {
        println!();
        println!("---------------------------------------------------------------");
        println!("       SELECCIÓN DE MODELOS PARA BACKTEST COMPLETO             ");
        println!("---------------------------------------------------------------");
        println!("  [1] 1D");
        println!("  [2] 4H");
        println!("  [3] 1H");
        println!("  [4] 15m");
        println!("  [5] 5m");
        println!("  [ALL] Todos (1D + 4H + 1H + 15m + 5m)");
        println!("  [Enter] Por defecto (1D + 4H + 1H)");
        println!("---------------------------------------------------------------");

        loop {
            print!("Modelos (ej. 1,2,3 o 1D+4H+15m o ALL) [Enter=1D+4H+1H]: ");
            let line = InputReader::read_line();
            match Self::parse_selection(&line) {
                Ok(tfs) => return tfs,
                Err(e) => println!("❌ {}", e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_selection_default() {
        assert_eq!(
            CompleteTimeframeSelector::parse_selection("").unwrap(),
            vec![Timeframe::D1, Timeframe::H4, Timeframe::H1]
        );
        assert_eq!(
            CompleteTimeframeSelector::parse_selection("   \t  ").unwrap(),
            vec![Timeframe::D1, Timeframe::H4, Timeframe::H1]
        );
    }

    #[test]
    fn test_parse_selection_all() {
        let expected = vec![
            Timeframe::D1,
            Timeframe::H4,
            Timeframe::H1,
            Timeframe::M15,
            Timeframe::M5,
        ];
        assert_eq!(CompleteTimeframeSelector::parse_selection("ALL").unwrap(), expected);
        assert_eq!(CompleteTimeframeSelector::parse_selection("todos").unwrap(), expected);
        assert_eq!(CompleteTimeframeSelector::parse_selection(" * ").unwrap(), expected);
    }

    #[test]
    fn test_parse_selection_numbers_and_names() {
        assert_eq!(
            CompleteTimeframeSelector::parse_selection("1,2,5").unwrap(),
            vec![Timeframe::D1, Timeframe::H4, Timeframe::M5]
        );
        assert_eq!(
            CompleteTimeframeSelector::parse_selection("d1+H4 15m m5").unwrap(),
            vec![Timeframe::D1, Timeframe::H4, Timeframe::M15, Timeframe::M5]
        );
    }

    #[test]
    fn test_parse_selection_mixed_and_dedup() {
        assert_eq!(
            CompleteTimeframeSelector::parse_selection("5, 1D + 5m, 3, h1, 4, M15").unwrap(),
            vec![Timeframe::M5, Timeframe::D1, Timeframe::H1, Timeframe::M15]
        );
    }

    #[test]
    fn test_parse_selection_invalid() {
        assert!(CompleteTimeframeSelector::parse_selection("6").is_err());
        assert!(CompleteTimeframeSelector::parse_selection("1D,30m").is_err());
        assert!(CompleteTimeframeSelector::parse_selection(",").is_err());
    }
}
