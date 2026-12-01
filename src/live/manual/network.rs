use crate::cli::InputReader;
use crate::live::BingxClient;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkMode {
    Vst,
    Mainnet,
}

impl NetworkMode {
    pub fn is_vst(self) -> bool {
        matches!(self, Self::Vst)
    }

    pub fn is_mainnet(self) -> bool {
        matches!(self, Self::Mainnet)
    }

    pub fn base_url(self) -> &'static str {
        BingxClient::base_url(self.is_vst())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Vst => "VST (DEMO)",
            Self::Mainnet => "MAINNET (REAL)",
        }
    }

    pub fn parse_flag(arg: &str) -> Option<Self> {
        match arg.trim() {
            "--vst" => Some(Self::Vst),
            "--mainnet" => Some(Self::Mainnet),
            _ => None,
        }
    }

    pub fn parse_choice(input: &str) -> Option<Self> {
        match input.trim().to_ascii_lowercase().as_str() {
            "1" | "vst" => Some(Self::Vst),
            "2" | "mainnet" | "real" => Some(Self::Mainnet),
            _ => None,
        }
    }

    pub fn print_banner(self) {
        println!();
        match self {
            Self::Mainnet => {
                println!("\x1b[1;31m===============================================================");
                println!("  MAINNET - DINERO REAL  |  {}", self.base_url());
                println!("===============================================================\x1b[0m");
            }
            Self::Vst => {
                println!("===============================================================");
                println!("  VST DEMO               |  {}", self.base_url());
                println!("===============================================================");
            }
        }
    }
}

pub fn prompt_network_selection() -> Option<NetworkMode> {
    loop {
        println!();
        println!("--- SELECCIONAR RED BINGX ---");
        println!("  [1] VST (Demo - open-api-vst.bingx.com)");
        println!("  [2] MAINNET (Dinero Real - open-api.bingx.com)");
        println!("  [0] Cancelar / Volver");
        print!("Red [0-2]: ");
        let choice = InputReader::read_line();
        if choice == "0" {
            return None;
        }
        if let Some(mode) = NetworkMode::parse_choice(&choice) {
            return Some(mode);
        }
        println!("Opción de red inválida. Elige 1 (VST), 2 (MAINNET) o 0.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_network_to_base_url_selection() {
        assert_eq!(NetworkMode::Vst.base_url(), "https://open-api-vst.bingx.com");
        assert_eq!(NetworkMode::Mainnet.base_url(), "https://open-api.bingx.com");
        assert!(NetworkMode::Vst.is_vst());
        assert!(!NetworkMode::Vst.is_mainnet());
        assert!(!NetworkMode::Mainnet.is_vst());
        assert!(NetworkMode::Mainnet.is_mainnet());
    }

    #[test]
    fn test_parse_network_flag_and_choice() {
        assert_eq!(NetworkMode::parse_flag("--vst"), Some(NetworkMode::Vst));
        assert_eq!(NetworkMode::parse_flag("--mainnet"), Some(NetworkMode::Mainnet));
        assert_eq!(NetworkMode::parse_flag("--other"), None);
        assert_eq!(NetworkMode::parse_choice("1"), Some(NetworkMode::Vst));
        assert_eq!(NetworkMode::parse_choice("vst"), Some(NetworkMode::Vst));
        assert_eq!(NetworkMode::parse_choice("2"), Some(NetworkMode::Mainnet));
        assert_eq!(NetworkMode::parse_choice("MAINNET"), Some(NetworkMode::Mainnet));
        assert_eq!(NetworkMode::parse_choice("0"), None);
    }
}
