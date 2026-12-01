pub struct ClientOrderIdGenerator;

impl ClientOrderIdGenerator {
    pub fn generate(tf: &str, ts_secs: i64, action: &str, acc_id: i64) -> String {
        let tf_clean: String = tf
            .trim()
            .to_uppercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let action_clean: String = action
            .trim()
            .to_uppercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let raw_id = format!("GBT-{}-{}-{}-{}", tf_clean, ts_secs, action_clean, acc_id);
        if raw_id.len() > 40 {
            raw_id.chars().take(40).collect()
        } else {
            raw_id
        }
    }
}

pub fn is_duplicate_order_response(code: i64, msg: &str) -> bool {
    let lower_msg = msg.to_lowercase();
    lower_msg.contains("clientorderid")
        || lower_msg.contains("client_order_id")
        || lower_msg.contains("duplicate")
        || lower_msg.contains("already exist")
        || lower_msg.contains("repeat")
        || code == 100414
        || (code == 100001 && (lower_msg.contains("exist") || lower_msg.contains("order")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deterministic_client_order_id() {
        let id1 = ClientOrderIdGenerator::generate("15m", 1771765200, "OL", 1);
        let id2 = ClientOrderIdGenerator::generate("15M", 1771765200, "ol", 1);
        assert_eq!(id1, id2);
        assert_eq!(id1, "GBT-15M-1771765200-OL-1");
        assert!(id1.len() <= 40);
    }

    #[test]
    fn test_max_length_40() {
        let id = ClientOrderIdGenerator::generate("15M", 1771765200, "VERYLONGACTIONNAME", 1234567890);
        assert_eq!(id.len(), 40);
    }

    #[test]
    fn test_duplicate_detection() {
        assert!(is_duplicate_order_response(100414, "Order clientOrderId already exists"));
        assert!(is_duplicate_order_response(100001, "clientOrderID repeat"));
        assert!(is_duplicate_order_response(100001, "order already exist"));
        assert!(is_duplicate_order_response(0, "duplicate order rejected"));
        assert!(!is_duplicate_order_response(100001, "insufficient margin"));
    }
}
