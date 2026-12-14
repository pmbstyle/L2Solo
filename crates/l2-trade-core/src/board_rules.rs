//! AFK trade board constants and record-type classification rules.

pub const SELL: i32 = 1;
pub const BUY: i32 = 3;

pub const KINDS: [&str; 4] = ["shop", "sell_ad", "buy_ad", "order"];

pub const BOT_SELL_ADS: i32 = 5;
pub const BOT_BUY_ADS: i32 = 5;
pub const BOT_ORDERS: i32 = 1;

pub fn is_kind(kind: &str) -> bool {
    KINDS.contains(&kind)
}

pub fn store_type_for(kind: &str, store_type: i32) -> i32 {
    match kind {
        "sell_ad" => SELL,
        "buy_ad" | "order" => BUY,
        _ => store_type,
    }
}

pub fn is_bot_account(account: Option<&str>) -> bool {
    account.is_some_and(|a| a.starts_with("bot_"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_and_store_type_rules() {
        assert!(is_kind("shop"));
        assert!(is_kind("sell_ad"));
        assert!(is_kind("buy_ad"));
        assert!(is_kind("order"));
        assert!(!is_kind("unknown"));

        assert_eq!(store_type_for("sell_ad", 3), SELL);
        assert_eq!(store_type_for("buy_ad", 1), BUY);
        assert_eq!(store_type_for("order", 1), BUY);
        assert_eq!(store_type_for("shop", 1), 1);
        assert_eq!(store_type_for("shop", 3), 3);

        assert!(is_bot_account(Some("bot_12")));
        assert!(!is_bot_account(Some("player_1")));
        assert!(!is_bot_account(None));
    }
}
