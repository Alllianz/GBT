use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use hmac::{Hmac, Mac};
use reqwest::Client;
use serde_json::Value;
use sha2::Sha256;
use super::bingx_types::{
    BingxAccountConfig, BingxAccountInfo, BingxOpenOrder, BingxPosition, OrderPlacementResult,
};
use super::client_order_id::is_duplicate_order_response;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub struct BingxClient {
    client: Client,
    precision_cache: Arc<Mutex<HashMap<(bool, String), (usize, usize)>>>,
}

impl Default for BingxClient {
    fn default() -> Self {
        Self::new().unwrap_or_else(|_| Self {
            client: Client::new(),
            precision_cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }
}

impl BingxClient {
    const RECV_WINDOW_MS: &'static str = "5000";
    const DEFAULT_QTY_PRECISION: usize = 4;
    const DEFAULT_PRICE_PRECISION: usize = 1;

    pub fn new() -> Result<Self, String> {
        let client = Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {}", e))?;
        Ok(Self {
            client,
            precision_cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn base_url(is_vst: bool) -> &'static str {
        if is_vst {
            "https://open-api-vst.bingx.com"
        } else {
            "https://open-api.bingx.com"
        }
    }

    pub fn normalize_symbol(symbol: &str) -> String {
        let trimmed = symbol.trim().to_uppercase();
        if trimmed.contains('-') {
            trimmed
        } else if trimmed.ends_with("USDT") && trimmed.len() > 4 {
            let base = &trimmed[..trimmed.len() - 4];
            format!("{}-USDT", base)
        } else {
            trimmed.replace("USDT", "-USDT")
        }
    }

    fn sign(secret: &str, query: &str) -> Result<String, String> {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
            .map_err(|e| format!("HMAC key error: {}", e))?;
        mac.update(query.as_bytes());
        Ok(hex::encode(mac.finalize().into_bytes()))
    }

    fn encode_query_value(val: &str) -> String {
        let mut out = String::with_capacity(val.len());
        for ch in val.chars() {
            match ch {
                '{' => out.push_str("%7B"),
                '}' => out.push_str("%7D"),
                '"' => out.push_str("%22"),
                ':' => out.push_str("%3A"),
                ',' => out.push_str("%2C"),
                ' ' => out.push_str("%20"),
                _ => out.push(ch),
            }
        }
        out
    }

    fn build_signed_queries(params: &mut BTreeMap<&str, String>, timestamp: i64) -> (String, String) {
        params.insert("recvWindow", Self::RECV_WINDOW_MS.to_string());
        params.insert("timestamp", timestamp.to_string());
        let raw_query = params
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join("&");
        let encoded_query = params
            .iter()
            .map(|(k, v)| format!("{}={}", k, Self::encode_query_value(v)))
            .collect::<Vec<_>>()
            .join("&");
        (raw_query, encoded_query)
    }

    pub fn format_qty(quantity: f64, decimals: usize) -> String {
        if !quantity.is_finite() || quantity <= 0.0 {
            return format!("{:.*}", decimals, 0.0);
        }
        let factor = 10_f64.powi(decimals.min(12) as i32);
        let floored = ((quantity + 1e-12) * factor).floor() / factor;
        format!("{:.*}", decimals.min(12), floored)
    }

    pub fn format_tp_sl_price_with_precision(price: f64, decimals: usize) -> String {
        let prec = decimals.min(12);
        let factor = 10_f64.powi(prec as i32);
        let rounded = (price * factor).round() / factor;
        format!("{:.*}", prec, rounded)
    }

    #[cfg(test)]
    fn build_market_order_queries(
        symbol: &str,
        side: &str,
        position_side: &str,
        qty_str: &str,
        client_order_id: &str,
        stop_loss: Option<f64>,
        take_profit: Option<f64>,
        timestamp: i64,
    ) -> (String, String) {
        Self::build_market_order_queries_with_precision(
            symbol,
            side,
            position_side,
            qty_str,
            client_order_id,
            stop_loss,
            take_profit,
            Self::DEFAULT_PRICE_PRECISION,
            timestamp,
        )
    }

    fn build_market_order_queries_with_precision(
        symbol: &str,
        side: &str,
        position_side: &str,
        qty_str: &str,
        client_order_id: &str,
        stop_loss: Option<f64>,
        take_profit: Option<f64>,
        price_precision: usize,
        timestamp: i64,
    ) -> (String, String) {
        let mut params = BTreeMap::new();
        if !client_order_id.is_empty() {
            params.insert("clientOrderID", client_order_id.to_string());
        }
        params.insert("positionSide", position_side.to_string());
        params.insert("quantity", qty_str.to_string());
        params.insert("side", side.to_string());
        if let Some(sl) = stop_loss.filter(|p| p.is_finite() && *p > 0.0) {
            let sl_price = Self::format_tp_sl_price_with_precision(sl, price_precision);
            params.insert(
                "stopLoss",
                format!(
                    r#"{{"type":"STOP_MARKET","stopPrice":{},"workingType":"MARK_PRICE"}}"#,
                    sl_price
                ),
            );
        }
        params.insert("symbol", symbol.to_string());
        if let Some(tp) = take_profit.filter(|p| p.is_finite() && *p > 0.0) {
            let tp_price = Self::format_tp_sl_price_with_precision(tp, price_precision);
            params.insert(
                "takeProfit",
                format!(
                    r#"{{"type":"TAKE_PROFIT_MARKET","stopPrice":{},"workingType":"MARK_PRICE"}}"#,
                    tp_price
                ),
            );
        }
        params.insert("type", "MARKET".to_string());
        Self::build_signed_queries(&mut params, timestamp)
    }

    fn parse_f64(val: Option<&Value>) -> f64 {
        val.and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .or_else(|| v.as_f64())
                .or_else(|| v.as_i64().map(|n| n as f64))
        })
        .unwrap_or(0.0)
    }

    fn parse_usize(val: Option<&Value>) -> Option<usize> {
        val.and_then(|v| {
            v.as_u64()
                .map(|n| n as usize)
                .or_else(|| v.as_i64().filter(|&n| n >= 0).map(|n| n as usize))
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<usize>().ok()))
        })
        .map(|n| n.min(12))
    }

    fn parse_order_id(val: Option<&Value>) -> String {
        val.and_then(|v| {
            v.as_str()
                .map(|s| s.to_string())
                .or_else(|| v.as_i64().map(|n| n.to_string()))
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default()
    }

    fn parse_contract_precision(json: &Value, normalized_symbol: &str) -> Option<(usize, usize)> {
        let data = json.get("data")?;
        let item = if let Some(arr) = data.as_array() {
            arr.iter()
                .find(|entry| {
                    entry
                        .get("symbol")
                        .and_then(|s| s.as_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case(normalized_symbol))
                })
                .or_else(|| arr.first())?
        } else if data.is_object() {
            data
        } else {
            return None;
        };

        let qty_prec = Self::parse_usize(
            item.get("quantityPrecision")
                .or_else(|| item.get("sizePrecision")),
        )?;
        let price_prec = Self::parse_usize(item.get("pricePrecision"))?;
        Some((qty_prec, price_prec))
    }

    pub async fn test_connection(&self, cfg: &BingxAccountConfig) -> Result<BingxAccountInfo, String> {
        self.get_balance(cfg).await
    }

    pub async fn fetch_symbol_precision(&self, symbol: &str) -> (usize, usize) {
        self.fetch_symbol_precision_env(false, symbol).await
    }

    pub async fn fetch_symbol_precision_env(&self, is_vst: bool, symbol: &str) -> (usize, usize) {
        let normalized_symbol = Self::normalize_symbol(symbol);
        if let Some(&cached) = self
            .precision_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(is_vst, normalized_symbol.clone()))
        {
            return cached;
        }

        let url = format!(
            "{}/openApi/swap/v2/quote/contracts?symbol={}",
            Self::base_url(is_vst),
            normalized_symbol
        );
        let fallback = (Self::DEFAULT_QTY_PRECISION, Self::DEFAULT_PRICE_PRECISION);

        let Ok(res) = self.client.get(&url).send().await else {
            return fallback;
        };
        if !res.status().is_success() {
            return fallback;
        }
        let Ok(text) = res.text().await else {
            return fallback;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            return fallback;
        };
        if json.get("code").and_then(|c| c.as_i64()) != Some(0) {
            return fallback;
        }

        if let Some(prec) = Self::parse_contract_precision(&json, &normalized_symbol) {
            self.precision_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert((is_vst, normalized_symbol), prec);
            prec
        } else {
            fallback
        }
    }

    pub async fn ensure_hedge_mode(&self, cfg: &BingxAccountConfig) -> Result<(), String> {
        let base_url = Self::base_url(cfg.is_vst);
        let timestamp = chrono::Utc::now().timestamp_millis();
        let mut params = BTreeMap::new();
        params.insert("dualSidePosition", "true".to_string());
        let (raw_query, encoded_query) = Self::build_signed_queries(&mut params, timestamp);
        let signature = Self::sign(&cfg.api_secret, &raw_query)?;
        let url = format!(
            "{}/openApi/swap/v1/trade/positionSide/dual?{}&signature={}",
            base_url, encoded_query, signature
        );

        let res = self
            .client
            .post(&url)
            .header("X-BX-APIKEY", &cfg.api_key)
            .send()
            .await
            .map_err(|e| format!("BingX HTTP connection error: {}", e))?;

        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| format!("BingX response read error: {}", e))?;

        if !status.is_success() {
            return Err(format!("BingX HTTP error ({}): {}", status, text));
        }

        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid BingX JSON response: {} | body: {}", e, text))?;

        let code = json
            .get("code")
            .and_then(|c| c.as_i64())
            .ok_or_else(|| format!("Missing BingX response code | body: {}", text))?;

        if code == 0 {
            return Ok(());
        }

        let msg = json.get("msg").and_then(|m| m.as_str()).unwrap_or("Unknown error");
        let lower = msg.to_lowercase();
        if lower.contains("no need")
            || lower.contains("not need")
            || lower.contains("already")
            || lower.contains("unchanged")
            || lower.contains("same")
        {
            Ok(())
        } else {
            Err(format!("BingX hedge mode error (code {}): {}", code, msg))
        }
    }

    pub async fn get_balance(&self, cfg: &BingxAccountConfig) -> Result<BingxAccountInfo, String> {
        let base_url = Self::base_url(cfg.is_vst);
        let timestamp = chrono::Utc::now().timestamp_millis();
        let mut params = BTreeMap::new();
        let (raw_query, encoded_query) = Self::build_signed_queries(&mut params, timestamp);
        let signature = Self::sign(&cfg.api_secret, &raw_query)?;
        let url = format!(
            "{}/openApi/swap/v2/user/balance?{}&signature={}",
            base_url, encoded_query, signature
        );

        let res = self
            .client
            .get(&url)
            .header("X-BX-APIKEY", &cfg.api_key)
            .send()
            .await
            .map_err(|e| format!("BingX HTTP connection error: {}", e))?;

        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| format!("BingX response read error: {}", e))?;

        if !status.is_success() {
            return Err(format!("BingX HTTP error ({}): {}", status, text));
        }

        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid BingX JSON response: {} | body: {}", e, text))?;

        let code = json
            .get("code")
            .and_then(|c| c.as_i64())
            .ok_or_else(|| format!("Missing BingX response code | body: {}", text))?;

        if code != 0 {
            let msg = json.get("msg").and_then(|m| m.as_str()).unwrap_or("Unknown error");
            return Err(format!("BingX API error (code {}): {}", code, msg));
        }

        let data = json
            .get("data")
            .and_then(|d| d.get("balance"))
            .ok_or_else(|| "Missing data.balance in BingX balance response".to_string())?;

        let balance = Self::parse_f64(data.get("balance"));
        let available_margin = Self::parse_f64(data.get("availableMargin"));
        let equity = if data.get("equity").is_some() {
            Self::parse_f64(data.get("equity"))
        } else {
            balance + Self::parse_f64(data.get("unrealizedProfit"))
        };

        Ok(BingxAccountInfo {
            name: cfg.name.clone(),
            is_vst: cfg.is_vst,
            balance,
            equity,
            available_margin,
        })
    }

    pub async fn set_leverage(
        &self,
        cfg: &BingxAccountConfig,
        symbol: &str,
        side: &str,
        leverage: u32,
    ) -> Result<(), String> {
        let base_url = Self::base_url(cfg.is_vst);
        let normalized_symbol = Self::normalize_symbol(symbol);
        let side_upper = side.trim().to_uppercase();
        let timestamp = chrono::Utc::now().timestamp_millis();
        let mut params = BTreeMap::new();
        params.insert("leverage", leverage.to_string());
        params.insert("side", side_upper);
        params.insert("symbol", normalized_symbol);
        let (raw_query, encoded_query) = Self::build_signed_queries(&mut params, timestamp);
        let signature = Self::sign(&cfg.api_secret, &raw_query)?;
        let url = format!(
            "{}/openApi/swap/v2/trade/leverage?{}&signature={}",
            base_url, encoded_query, signature
        );

        let res = self
            .client
            .post(&url)
            .header("X-BX-APIKEY", &cfg.api_key)
            .send()
            .await
            .map_err(|e| format!("BingX HTTP connection error: {}", e))?;

        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| format!("BingX response read error: {}", e))?;

        if !status.is_success() {
            return Err(format!("BingX HTTP error ({}): {}", status, text));
        }

        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid BingX JSON response: {} | body: {}", e, text))?;

        let code = json
            .get("code")
            .and_then(|c| c.as_i64())
            .ok_or_else(|| format!("Missing BingX response code | body: {}", text))?;

        if code == 0 {
            Ok(())
        } else {
            let msg = json.get("msg").and_then(|m| m.as_str()).unwrap_or("Unknown error");
            Err(format!("BingX leverage error (code {}): {}", code, msg))
        }
    }

    pub async fn fetch_mark_price(&self, is_vst: bool, symbol: &str) -> Result<f64, String> {
        let normalized_symbol = Self::normalize_symbol(symbol);
        let base_url = Self::base_url(is_vst);
        let premium_url = format!(
            "{}/openApi/swap/v2/quote/premiumIndex?symbol={}",
            base_url, normalized_symbol
        );
        if let Ok(res) = self.client.get(&premium_url).send().await {
            if res.status().is_success() {
                if let Ok(text) = res.text().await {
                    if let Ok(json) = serde_json::from_str::<Value>(&text) {
                        if json.get("code").and_then(|c| c.as_i64()) == Some(0) {
                            if let Some(data) = json.get("data") {
                                let item = if let Some(arr) = data.as_array() {
                                    arr.iter()
                                        .find(|e| {
                                            e.get("symbol")
                                                .and_then(|s| s.as_str())
                                                .is_some_and(|s| s.eq_ignore_ascii_case(&normalized_symbol))
                                        })
                                        .or_else(|| arr.first())
                                } else {
                                    Some(data)
                                };
                                if let Some(entry) = item {
                                    let mark = Self::parse_f64(
                                        entry.get("markPrice").or_else(|| entry.get("indexPrice")),
                                    );
                                    if mark.is_finite() && mark > 0.0 {
                                        return Ok(mark);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let price_url = format!(
            "{}/openApi/swap/v2/quote/price?symbol={}",
            base_url, normalized_symbol
        );
        let res = self
            .client
            .get(&price_url)
            .send()
            .await
            .map_err(|e| format!("BingX HTTP connection error: {}", e))?;
        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| format!("BingX response read error: {}", e))?;
        if !status.is_success() {
            return Err(format!("BingX HTTP error ({}): {}", status, text));
        }
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid BingX JSON response: {} | body: {}", e, text))?;
        let code = json
            .get("code")
            .and_then(|c| c.as_i64())
            .ok_or_else(|| format!("Missing BingX response code | body: {}", text))?;
        if code != 0 {
            let msg = json.get("msg").and_then(|m| m.as_str()).unwrap_or("Unknown error");
            return Err(format!("BingX price error (code {}): {}", code, msg));
        }
        let data = json
            .get("data")
            .ok_or_else(|| format!("Missing data in BingX price response | body: {}", text))?;
        let item = if let Some(arr) = data.as_array() {
            arr.first()
                .ok_or_else(|| format!("Empty data array in BingX price response | body: {}", text))?
        } else {
            data
        };
        let px = Self::parse_f64(item.get("price").or_else(|| item.get("markPrice")));
        if px.is_finite() && px > 0.0 {
            Ok(px)
        } else {
            Err(format!("Invalid mark/last price for {} | body: {}", normalized_symbol, text))
        }
    }

    pub async fn get_open_positions(
        &self,
        cfg: &BingxAccountConfig,
        symbol: &str,
    ) -> Result<Vec<BingxPosition>, String> {
        self.fetch_positions(cfg, Some(symbol)).await
    }

    pub async fn fetch_positions(
        &self,
        cfg: &BingxAccountConfig,
        symbol: Option<&str>,
    ) -> Result<Vec<BingxPosition>, String> {
        let base_url = Self::base_url(cfg.is_vst);
        let normalized_symbol = symbol.map(Self::normalize_symbol);
        let timestamp = chrono::Utc::now().timestamp_millis();
        let mut params = BTreeMap::new();
        if let Some(ref sym) = normalized_symbol {
            params.insert("symbol", sym.clone());
        }
        let (raw_query, encoded_query) = Self::build_signed_queries(&mut params, timestamp);
        let signature = Self::sign(&cfg.api_secret, &raw_query)?;
        let url = format!(
            "{}/openApi/swap/v2/user/positions?{}&signature={}",
            base_url, encoded_query, signature
        );

        let res = self
            .client
            .get(&url)
            .header("X-BX-APIKEY", &cfg.api_key)
            .send()
            .await
            .map_err(|e| format!("BingX HTTP connection error: {}", e))?;

        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| format!("BingX response read error: {}", e))?;

        if !status.is_success() {
            return Err(format!("BingX HTTP error ({}): {}", status, text));
        }

        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid BingX JSON response: {} | body: {}", e, text))?;

        let code = json
            .get("code")
            .and_then(|c| c.as_i64())
            .ok_or_else(|| format!("Missing BingX response code | body: {}", text))?;

        if code != 0 {
            let msg = json.get("msg").and_then(|m| m.as_str()).unwrap_or("Unknown error");
            return Err(format!("BingX positions error (code {}): {}", code, msg));
        }

        let Some(items) = json.get("data").and_then(|d| d.as_array()) else {
            return Ok(Vec::new());
        };

        let mut positions = Vec::new();
        for pos in items {
            let raw_amt = Self::parse_f64(
                pos.get("positionAmt")
                    .or_else(|| pos.get("availableAmt"))
                    .or_else(|| pos.get("volume")),
            );
            if raw_amt.abs() < 1e-8 {
                continue;
            }

            let pos_side_raw = pos
                .get("positionSide")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .to_uppercase();
            let side_raw = pos
                .get("side")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .to_uppercase();

            let position_side = if pos_side_raw == "LONG" || pos_side_raw == "SHORT" {
                pos_side_raw
            } else if side_raw == "SELL" || raw_amt < 0.0 {
                "SHORT".to_string()
            } else {
                "LONG".to_string()
            };

            let pos_symbol = pos
                .get("symbol")
                .and_then(|s| s.as_str())
                .map(|s| s.to_string())
                .or_else(|| normalized_symbol.clone())
                .unwrap_or_default();

            let avg_price = Self::parse_f64(
                pos.get("avgPrice").or_else(|| pos.get("entryPrice")),
            );
            let unrealized_profit = Self::parse_f64(
                pos.get("unrealizedProfit").or_else(|| pos.get("unrealizedPNL")),
            );

            positions.push(BingxPosition {
                symbol: pos_symbol,
                position_side,
                position_amt: raw_amt.abs(),
                avg_price,
                unrealized_profit,
            });
        }

        Ok(positions)
    }

    fn build_open_market_order_url(
        cfg: &BingxAccountConfig,
        symbol: &str,
        side: &str,
        position_side: &str,
        qty_str: &str,
        client_order_id: &str,
        stop_loss: Option<f64>,
        take_profit: Option<f64>,
        price_precision: usize,
        timestamp: i64,
    ) -> Result<(String, String, String, String), String> {
        let base_url = Self::base_url(cfg.is_vst);
        let (raw_query, encoded_query) = Self::build_market_order_queries_with_precision(
            symbol,
            side,
            position_side,
            qty_str,
            client_order_id,
            stop_loss,
            take_profit,
            price_precision,
            timestamp,
        );
        let signature = Self::sign(&cfg.api_secret, &raw_query)?;
        let url = format!(
            "{}/openApi/swap/v2/trade/order?{}&signature={}",
            base_url, encoded_query, signature
        );
        Ok((url, raw_query, encoded_query, signature))
    }

    pub async fn open_market_order(
        &self,
        cfg: &BingxAccountConfig,
        symbol: &str,
        side: &str,
        position_side: &str,
        quantity: f64,
        client_order_id: &str,
        stop_loss: Option<f64>,
        take_profit: Option<f64>,
    ) -> Result<OrderPlacementResult, String> {
        let (res, _raw) = self
            .open_market_order_with_raw(
                cfg,
                symbol,
                side,
                position_side,
                quantity,
                client_order_id,
                stop_loss,
                take_profit,
            )
            .await?;
        Ok(res)
    }

    pub async fn open_market_order_with_raw(
        &self,
        cfg: &BingxAccountConfig,
        symbol: &str,
        side: &str,
        position_side: &str,
        quantity: f64,
        client_order_id: &str,
        stop_loss: Option<f64>,
        take_profit: Option<f64>,
    ) -> Result<(OrderPlacementResult, String), String> {
        let normalized_symbol = Self::normalize_symbol(symbol);
        let side_upper = side.trim().to_uppercase();
        let pos_side_upper = position_side.trim().to_uppercase();
        let (qty_prec, price_prec) = self
            .fetch_symbol_precision_env(cfg.is_vst, &normalized_symbol)
            .await;
        let qty_str = Self::format_qty(quantity, qty_prec);
        let qty_val: f64 = qty_str.parse().unwrap_or(0.0);
        if qty_val <= 0.0 {
            return Err(format!(
                "Order quantity is below minimum precision ({} decimals).",
                qty_prec
            ));
        }

        let timestamp = chrono::Utc::now().timestamp_millis();
        let (url, _raw_query, _encoded_query, _signature) = Self::build_open_market_order_url(
            cfg,
            &normalized_symbol,
            &side_upper,
            &pos_side_upper,
            &qty_str,
            client_order_id,
            stop_loss,
            take_profit,
            price_prec,
            timestamp,
        )?;

        let res = self
            .client
            .post(&url)
            .header("X-BX-APIKEY", &cfg.api_key)
            .send()
            .await
            .map_err(|e| format!("BingX HTTP connection error: {}", e))?;

        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| format!("BingX response read error: {}", e))?;

        if !status.is_success() {
            return Err(format!("BingX HTTP error ({}): {}", status, text));
        }

        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid BingX JSON response: {} | body: {}", e, text))?;

        let code = json
            .get("code")
            .and_then(|c| c.as_i64())
            .ok_or_else(|| format!("Missing BingX response code | body: {}", text))?;

        if code == 0 {
            let data = json.get("data").unwrap_or(&json);
            let order_obj = data.get("order").unwrap_or(data);
            let order_id = Self::parse_order_id(
                order_obj.get("orderId").or_else(|| order_obj.get("orderID")),
            );
            Ok((
                OrderPlacementResult::Placed {
                    order_id,
                    client_order_id: client_order_id.to_string(),
                },
                text,
            ))
        } else {
            let msg = json.get("msg").and_then(|m| m.as_str()).unwrap_or("Unknown error");
            if is_duplicate_order_response(code, msg) {
                Ok((
                    OrderPlacementResult::DuplicateIgnored {
                        client_order_id: client_order_id.to_string(),
                    },
                    text,
                ))
            } else {
                Err(format!("BingX order error (code {}): {}", code, msg))
            }
        }
    }

    pub async fn fetch_open_orders(
        &self,
        cfg: &BingxAccountConfig,
        symbol: Option<&str>,
    ) -> Result<Vec<BingxOpenOrder>, String> {
        let base_url = Self::base_url(cfg.is_vst);
        let normalized_symbol = symbol.map(Self::normalize_symbol);
        let timestamp = chrono::Utc::now().timestamp_millis();
        let mut params = BTreeMap::new();
        if let Some(ref sym) = normalized_symbol {
            params.insert("symbol", sym.clone());
        }
        let (raw_query, encoded_query) = Self::build_signed_queries(&mut params, timestamp);
        let signature = Self::sign(&cfg.api_secret, &raw_query)?;
        let url = format!(
            "{}/openApi/swap/v2/trade/openOrders?{}&signature={}",
            base_url, encoded_query, signature
        );

        let res = self
            .client
            .get(&url)
            .header("X-BX-APIKEY", &cfg.api_key)
            .send()
            .await
            .map_err(|e| format!("BingX HTTP connection error: {}", e))?;

        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| format!("BingX response read error: {}", e))?;

        if !status.is_success() {
            return Err(format!("BingX HTTP error ({}): {}", status, text));
        }

        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid BingX JSON response: {} | body: {}", e, text))?;

        let code = json
            .get("code")
            .and_then(|c| c.as_i64())
            .ok_or_else(|| format!("Missing BingX response code | body: {}", text))?;

        if code != 0 {
            let msg = json.get("msg").and_then(|m| m.as_str()).unwrap_or("Unknown error");
            return Err(format!("BingX openOrders error (code {}): {}", code, msg));
        }

        let Some(items) = json
            .get("data")
            .and_then(|d| d.get("orders").or(Some(d)))
            .and_then(|v| v.as_array())
        else {
            return Ok(Vec::new());
        };

        let mut orders = Vec::with_capacity(items.len());
        for ord in items {
            let order_id = Self::parse_order_id(
                ord.get("orderId").or_else(|| ord.get("orderID")),
            );
            if order_id.is_empty() {
                continue;
            }
            let ord_symbol = ord
                .get("symbol")
                .and_then(|s| s.as_str())
                .map(|s| s.trim().to_string())
                .or_else(|| normalized_symbol.clone())
                .unwrap_or_default();
            let side = ord
                .get("side")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .to_uppercase();
            let pos_side = ord
                .get("positionSide")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .to_uppercase();
            let ord_type = ord
                .get("type")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .to_uppercase();
            let orig_qty = Self::parse_f64(ord.get("origQty").or_else(|| ord.get("quantity")));
            let price = Self::parse_f64(ord.get("price"));
            let stop_price = Self::parse_f64(ord.get("stopPrice"));
            let status = ord
                .get("status")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .to_uppercase();
            let cid = ord
                .get("clientOrderId")
                .or_else(|| ord.get("clientOrderID"))
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            orders.push(BingxOpenOrder {
                order_id,
                symbol: ord_symbol,
                side,
                position_side: pos_side,
                order_type: ord_type,
                orig_qty,
                price,
                stop_price,
                status,
                client_order_id: cid,
            });
        }
        Ok(orders)
    }

    async fn get_open_orders(
        &self,
        cfg: &BingxAccountConfig,
        symbol: &str,
    ) -> Result<Vec<(String, String, String, String)>, String> {
        let orders = self.fetch_open_orders(cfg, Some(symbol)).await?;
        Ok(orders
            .into_iter()
            .map(|o| (o.order_id, o.position_side, o.order_type, o.client_order_id))
            .collect())
    }

    pub async fn cancel_all_open_orders(
        &self,
        cfg: &BingxAccountConfig,
        symbol: &str,
    ) -> Result<Vec<String>, String> {
        let normalized_symbol = Self::normalize_symbol(symbol);
        let open_orders = self.fetch_open_orders(cfg, Some(&normalized_symbol)).await?;
        let mut cancelled = Vec::with_capacity(open_orders.len());
        for ord in open_orders {
            self.cancel_order(cfg, &normalized_symbol, &ord.order_id).await?;
            cancelled.push(ord.order_id);
        }
        Ok(cancelled)
    }

    async fn cancel_order(
        &self,
        cfg: &BingxAccountConfig,
        symbol: &str,
        order_id: &str,
    ) -> Result<(), String> {
        let base_url = Self::base_url(cfg.is_vst);
        let normalized_symbol = Self::normalize_symbol(symbol);
        let timestamp = chrono::Utc::now().timestamp_millis();
        let mut params = BTreeMap::new();
        params.insert("orderId", order_id.to_string());
        params.insert("symbol", normalized_symbol);
        let (raw_query, encoded_query) = Self::build_signed_queries(&mut params, timestamp);
        let signature = Self::sign(&cfg.api_secret, &raw_query)?;
        let url = format!(
            "{}/openApi/swap/v2/trade/order?{}&signature={}",
            base_url, encoded_query, signature
        );

        let res = self
            .client
            .delete(&url)
            .header("X-BX-APIKEY", &cfg.api_key)
            .send()
            .await
            .map_err(|e| format!("BingX HTTP connection error: {}", e))?;

        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| format!("BingX response read error: {}", e))?;

        if !status.is_success() {
            return Err(format!("BingX HTTP error ({}): {}", status, text));
        }

        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid BingX JSON response: {} | body: {}", e, text))?;

        let code = json
            .get("code")
            .and_then(|c| c.as_i64())
            .ok_or_else(|| format!("Missing BingX response code | body: {}", text))?;

        if code == 0 {
            return Ok(());
        }

        let msg = json.get("msg").and_then(|m| m.as_str()).unwrap_or("Unknown error");
        let lower = msg.to_lowercase();
        if code == 101204
            || lower.contains("not exist")
            || lower.contains("not found")
            || lower.contains("filled")
            || lower.contains("cancel")
        {
            Ok(())
        } else {
            Err(format!("BingX cancel order error (code {}): {}", code, msg))
        }
    }

    async fn place_trigger_order(
        &self,
        cfg: &BingxAccountConfig,
        normalized_symbol: &str,
        side: &str,
        position_side: &str,
        order_type: &str,
        qty_str: &str,
        stop_price_str: &str,
        client_order_id: &str,
    ) -> Result<OrderPlacementResult, String> {
        let base_url = Self::base_url(cfg.is_vst);
        let timestamp = chrono::Utc::now().timestamp_millis();
        let mut params = BTreeMap::new();
        if !client_order_id.is_empty() {
            params.insert("clientOrderID", client_order_id.to_string());
        }
        params.insert("positionSide", position_side.to_string());
        params.insert("quantity", qty_str.to_string());
        params.insert("side", side.to_string());
        params.insert("stopPrice", stop_price_str.to_string());
        params.insert("symbol", normalized_symbol.to_string());
        params.insert("type", order_type.to_string());
        params.insert("workingType", "MARK_PRICE".to_string());

        let (raw_query, encoded_query) = Self::build_signed_queries(&mut params, timestamp);
        let signature = Self::sign(&cfg.api_secret, &raw_query)?;
        let url = format!(
            "{}/openApi/swap/v2/trade/order?{}&signature={}",
            base_url, encoded_query, signature
        );

        let res = self
            .client
            .post(&url)
            .header("X-BX-APIKEY", &cfg.api_key)
            .send()
            .await
            .map_err(|e| format!("BingX HTTP connection error: {}", e))?;

        let status = res.status();
        let text = res
            .text()
            .await
            .map_err(|e| format!("BingX response read error: {}", e))?;

        if !status.is_success() {
            return Err(format!("BingX HTTP error ({}): {}", status, text));
        }

        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid BingX JSON response: {} | body: {}", e, text))?;

        let code = json
            .get("code")
            .and_then(|c| c.as_i64())
            .ok_or_else(|| format!("Missing BingX response code | body: {}", text))?;

        if code == 0 {
            let data = json.get("data").unwrap_or(&json);
            let order_obj = data.get("order").unwrap_or(data);
            let order_id = Self::parse_order_id(
                order_obj.get("orderId").or_else(|| order_obj.get("orderID")),
            );
            Ok(OrderPlacementResult::Placed {
                order_id,
                client_order_id: client_order_id.to_string(),
            })
        } else {
            let msg = json.get("msg").and_then(|m| m.as_str()).unwrap_or("Unknown error");
            if is_duplicate_order_response(code, msg) {
                Ok(OrderPlacementResult::DuplicateIgnored {
                    client_order_id: client_order_id.to_string(),
                })
            } else {
                Err(format!(
                    "BingX {} order error (code {}): {}",
                    order_type, code, msg
                ))
            }
        }
    }

    pub async fn replace_sl_tp_orders(
        &self,
        cfg: &BingxAccountConfig,
        symbol: &str,
        position_side: &str,
        quantity: f64,
        stop_loss: Option<f64>,
        take_profit: Option<f64>,
        tf_tag: Option<&str>,
    ) -> Result<(), String> {
        let normalized_symbol = Self::normalize_symbol(symbol);
        let pos_side_upper = position_side.trim().to_uppercase();
        let tf_clean = tf_tag.map(|t| {
            t.trim()
                .to_uppercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
        });
        let tf_prefix = tf_clean
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| format!("GBT-{}-", t));

        let open_orders = self.get_open_orders(cfg, &normalized_symbol).await?;
        for (order_id, ord_pos_side, ord_type, ord_cid) in open_orders {
            if ord_pos_side != pos_side_upper {
                continue;
            }
            let is_sl_tp = matches!(
                ord_type.as_str(),
                "STOP_MARKET" | "STOP" | "TAKE_PROFIT_MARKET" | "TAKE_PROFIT"
            );
            if !is_sl_tp {
                continue;
            }
            if let Some(ref prefix) = tf_prefix {
                if ord_cid.starts_with("GBT-") && !ord_cid.starts_with(prefix) {
                    continue;
                }
            }
            self.cancel_order(cfg, &normalized_symbol, &order_id).await?;
        }

        let (qty_prec, price_prec) = self
            .fetch_symbol_precision_env(cfg.is_vst, &normalized_symbol)
            .await;
        let qty_str = Self::format_qty(quantity, qty_prec);
        let qty_val: f64 = qty_str.parse().unwrap_or(0.0);
        if qty_val <= 0.0 {
            return Ok(());
        }

        let close_side = if pos_side_upper == "LONG" {
            "SELL"
        } else {
            "BUY"
        };
        let ts_ms = chrono::Utc::now().timestamp_millis();
        let side_tag = if pos_side_upper == "LONG" { "L" } else { "S" };
        let tf_part = tf_clean
            .as_deref()
            .filter(|t| !t.is_empty())
            .unwrap_or("GEN");

        if let Some(sl) = stop_loss.filter(|p| p.is_finite() && *p > 0.0) {
            let stop_price_str = Self::format_tp_sl_price_with_precision(sl, price_prec);
            let cid: String = format!("GBT-{}-{}-SL{}-{}", tf_part, ts_ms, side_tag, cfg.id)
                .chars()
                .take(40)
                .collect();
            self.place_trigger_order(
                cfg,
                &normalized_symbol,
                close_side,
                &pos_side_upper,
                "STOP_MARKET",
                &qty_str,
                &stop_price_str,
                &cid,
            )
            .await?;
        }

        if let Some(tp) = take_profit.filter(|p| p.is_finite() && *p > 0.0) {
            let tp_price_str = Self::format_tp_sl_price_with_precision(tp, price_prec);
            let cid: String = format!("GBT-{}-{}-TP{}-{}", tf_part, ts_ms, side_tag, cfg.id)
                .chars()
                .take(40)
                .collect();
            self.place_trigger_order(
                cfg,
                &normalized_symbol,
                close_side,
                &pos_side_upper,
                "TAKE_PROFIT_MARKET",
                &qty_str,
                &tp_price_str,
                &cid,
            )
            .await?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_symbol() {
        assert_eq!(BingxClient::normalize_symbol("BTCUSDT"), "BTC-USDT");
        assert_eq!(BingxClient::normalize_symbol("BTC-USDT"), "BTC-USDT");
        assert_eq!(BingxClient::normalize_symbol("ethusdt"), "ETH-USDT");
    }

    #[test]
    fn test_build_market_order_queries_with_sl_tp() {
        let (raw, encoded) = BingxClient::build_market_order_queries(
            "BTC-USDT",
            "BUY",
            "LONG",
            "0.0100",
            "cid123",
            Some(95123.44),
            Some(105999.96),
            1700000000000,
        );
        assert_eq!(
            raw,
            "clientOrderID=cid123&positionSide=LONG&quantity=0.0100&recvWindow=5000&side=BUY&stopLoss={\"type\":\"STOP_MARKET\",\"stopPrice\":95123.4,\"workingType\":\"MARK_PRICE\"}&symbol=BTC-USDT&takeProfit={\"type\":\"TAKE_PROFIT_MARKET\",\"stopPrice\":106000.0,\"workingType\":\"MARK_PRICE\"}&timestamp=1700000000000&type=MARKET"
        );
        assert_eq!(
            encoded,
            "clientOrderID=cid123&positionSide=LONG&quantity=0.0100&recvWindow=5000&side=BUY&stopLoss=%7B%22type%22%3A%22STOP_MARKET%22%2C%22stopPrice%22%3A95123.4%2C%22workingType%22%3A%22MARK_PRICE%22%7D&symbol=BTC-USDT&takeProfit=%7B%22type%22%3A%22TAKE_PROFIT_MARKET%22%2C%22stopPrice%22%3A106000.0%2C%22workingType%22%3A%22MARK_PRICE%22%7D&timestamp=1700000000000&type=MARKET"
        );
        let sig_encoded = BingxClient::sign("test_secret", &encoded).unwrap();
        let sig_raw = BingxClient::sign("test_secret", &raw).unwrap();
        assert_ne!(sig_encoded, sig_raw);
    }

    #[test]
    fn test_parse_contract_precision_and_fallback() {
        let payload: Value = serde_json::json!({
            "code": 0,
            "data": [
                { "symbol": "ETH-USDT", "quantityPrecision": 3, "pricePrecision": 2 },
                { "symbol": "BTC-USDT", "quantityPrecision": 4, "pricePrecision": 1 }
            ]
        });
        assert_eq!(
            BingxClient::parse_contract_precision(&payload, "BTC-USDT"),
            Some((4, 1))
        );
        assert_eq!(
            BingxClient::parse_contract_precision(&payload, "ETH-USDT"),
            Some((3, 2))
        );
        let empty: Value = serde_json::json!({ "code": 0, "data": [] });
        assert_eq!(
            BingxClient::parse_contract_precision(&empty, "BTC-USDT"),
            None
        );
    }

    #[test]
    fn test_base_url_vst_and_prod() {
        assert_eq!(BingxClient::base_url(true), "https://open-api-vst.bingx.com");
        assert_eq!(BingxClient::base_url(false), "https://open-api.bingx.com");
    }

    #[test]
    fn test_build_signed_queries_includes_recv_window_5000() {
        let mut params = BTreeMap::new();
        params.insert("symbol", "BTC-USDT".to_string());
        params.insert(
            "stopLoss",
            r#"{"type":"STOP_MARKET","stopPrice":95000.0}"#.to_string(),
        );
        let (raw, encoded) = BingxClient::build_signed_queries(&mut params, 1_700_000_000_123);
        assert_eq!(params.get("recvWindow").map(String::as_str), Some("5000"));
        assert!(raw.contains("recvWindow=5000"));
        assert!(encoded.contains("recvWindow=5000"));
        assert!(encoded.contains("timestamp=1700000000123"));
    }

    #[test]
    fn test_open_market_order_signature_signs_raw_query_and_sends_encoded_query() {
        let cfg = BingxAccountConfig {
            id: 1,
            name: "VST_TEST".to_string(),
            timeframe: "4H".to_string(),
            api_key: "key_vst".to_string(),
            api_secret: "secret_vst_12345".to_string(),
            is_vst: true,
            enabled: true,
            capital_pct: 50.0,
            leverage: 10,
        };
        let (url, raw_query, encoded_query, sig) = BingxClient::build_open_market_order_url(
            &cfg,
            "BTC-USDT",
            "BUY",
            "LONG",
            "0.0250",
            "GBT-4H-1700000000-OL-1",
            Some(94123.45),
            Some(105876.54),
            1,
            1_700_000_000_000,
        )
        .unwrap();

        assert!(url.starts_with("https://open-api-vst.bingx.com/openApi/swap/v2/trade/order?"));
        let query_and_sig = url.split_once('?').unwrap().1;
        let (sent_query, sent_sig) = query_and_sig.rsplit_once("&signature=").unwrap();
        assert_eq!(sent_query, encoded_query);
        assert_eq!(sent_sig, sig);
        assert_ne!(raw_query, encoded_query);
        assert!(sent_query.contains("recvWindow=5000"));
        assert!(!sent_query.contains('{'));
        assert!(!sent_query.contains('"'));
        assert!(raw_query.contains(r#"stopLoss={"type":"STOP_MARKET","stopPrice":94123.5,"workingType":"MARK_PRICE"}"#));
        assert!(raw_query.contains(r#"takeProfit={"type":"TAKE_PROFIT_MARKET","stopPrice":105876.5,"workingType":"MARK_PRICE"}"#));

        let mut mac_raw = HmacSha256::new_from_slice(cfg.api_secret.as_bytes()).unwrap();
        mac_raw.update(raw_query.as_bytes());
        let expected_raw_sig = hex::encode(mac_raw.finalize().into_bytes());
        assert_eq!(sent_sig, expected_raw_sig);

        let mut mac_enc = HmacSha256::new_from_slice(cfg.api_secret.as_bytes()).unwrap();
        mac_enc.update(sent_query.as_bytes());
        let encoded_sig = hex::encode(mac_enc.finalize().into_bytes());
        assert_ne!(sent_sig, encoded_sig);
    }
}
