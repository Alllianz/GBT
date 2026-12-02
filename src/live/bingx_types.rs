use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BingxAccountConfig {
    pub id: i64,
    pub name: String,
    pub timeframe: String,
    pub api_key: String,
    pub api_secret: String,
    pub is_vst: bool,
    pub enabled: bool,
    pub capital_pct: f64,
    pub leverage: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BingxAccountInfo {
    pub name: String,
    pub is_vst: bool,
    pub balance: f64,
    pub equity: f64,
    pub available_margin: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BingxPosition {
    pub symbol: String,
    pub position_side: String,
    pub position_amt: f64,
    pub avg_price: f64,
    pub unrealized_profit: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BingxOpenOrder {
    pub order_id: String,
    pub symbol: String,
    pub side: String,
    pub position_side: String,
    pub order_type: String,
    pub orig_qty: f64,
    pub price: f64,
    pub stop_price: f64,
    pub status: String,
    pub client_order_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BingxOrderRecord {
    pub order_id: String,
    pub client_order_id: String,
    pub symbol: String,
    pub position_side: String,
    pub side: String,
    pub status: String,
    pub executed_qty: f64,
    pub avg_price: f64,
    pub update_time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderPlacementResult {
    Placed {
        order_id: String,
        client_order_id: String,
    },
    DuplicateIgnored {
        client_order_id: String,
    },
}
