//! E-Commerce Checkout & Loyalty Cart Engine (Tickets 1–24).
//!
//! All monetary values are integer cents (`0..=1_000_000_000`).
//! All divisions use integer floor division.

use serde::Deserialize;
use std::collections::BTreeMap;

pub const MAX_MONEY: u64 = 1_000_000_000;
pub const MIN_QTY: u64 = 1;
pub const MAX_QTY: u64 = 10_000;
pub const MAX_PCT: u64 = 100;
pub const MAX_TAX_BPS: u64 = 2_500;
pub const TAX_BPS_DENOM: u64 = 10_000;
pub const MIN_SKU_BYTES: usize = 1;
pub const MAX_SKU_BYTES: usize = 64;

const EXPRESS_SHIPPING_CENTS: u64 = 1_999;
const STANDARD_SHIPPING_CENTS: u64 = 799;
const FREE_SHIPPING_THRESHOLD_CENTS: u64 = 5_000;

const VIP_TIER_HIGH_THRESHOLD: u64 = 20_000;
const VIP_TIER_MID_THRESHOLD: u64 = 10_000;
const VIP_TIER_HIGH_PCT: u64 = 20;
const VIP_TIER_MID_PCT: u64 = 10;
const VIP_TIER_BASE_PCT: u64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    pub discounted: u64,
    pub shipping: u64,
    pub tax: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaymentSplit {
    pub gift_used: u64,
    pub card_charge: u64,
    pub gift_remaining: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefundOut {
    pub new_refunded: u64,
    pub remaining_refundable: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefundSplit {
    pub to_card: u64,
    pub to_gift: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreditSplit {
    pub credit_used: u64,
    pub remaining_due: u64,
    pub credit_after: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReturnCalc {
    pub restock_fee: u64,
    pub refund_to_customer: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreeWaySplit {
    pub credit_used: u64,
    pub gift_used: u64,
    pub card_charge: u64,
    pub credit_after: u64,
    pub gift_after: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CheckoutRequest {
    pub sku: String,
    pub unit_cents: u64,
    pub qty: u64,
    pub pct: u64,
    pub coupon_cents: u64,
    pub tax_bps: u64,
    pub is_express: bool,
}

/// Internal discount pipeline representation (Ticket 12 refactor).
#[derive(Debug, Clone, Copy)]
struct DiscountStack {
    pct: u64,
    coupon_cents: u64,
}

impl DiscountStack {
    fn apply(self, subtotal: u64) -> u64 {
        let after_pct = apply_pct_discount(subtotal, self.pct);
        apply_fixed_coupon(after_pct, self.coupon_cents)
    }
}

/// Ticket 1 — Line Item Subtotal.
pub fn line_total(unit_cents: u64, qty: u64) -> u64 {
    unit_cents * qty
}

/// Ticket 2 — Percentage Discount (floor division).
pub fn apply_pct_discount(subtotal: u64, pct: u64) -> u64 {
    let discount = ((subtotal as u128 * pct as u128) / 100) as u64;
    subtotal.saturating_sub(discount)
}

/// Ticket 3 — Fixed-Amount Coupon (never underflows below 0).
pub fn apply_fixed_coupon(subtotal: u64, coupon_cents: u64) -> u64 {
    subtotal.saturating_sub(coupon_cents)
}

/// Ticket 4 — Stackable Discounts (percentage first, then fixed coupon).
pub fn apply_stacked_discounts(subtotal: u64, pct: u64, coupon_cents: u64) -> u64 {
    DiscountStack { pct, coupon_cents }.apply(subtotal)
}

/// Ticket 5 — Tiered Shipping with Free-Shipping Threshold.
pub fn shipping_cost(discounted_subtotal: u64, is_express: bool) -> u64 {
    if discounted_subtotal == 0 {
        0
    } else if is_express {
        EXPRESS_SHIPPING_CENTS
    } else if discounted_subtotal >= FREE_SHIPPING_THRESHOLD_CENTS {
        0
    } else {
        STANDARD_SHIPPING_CENTS
    }
}

/// Ticket 6 — Sales Tax in Basis Points (floor division).
pub fn compute_tax(taxable_amount: u64, tax_bps: u64) -> u64 {
    ((taxable_amount as u128 * tax_bps as u128) / TAX_BPS_DENOM as u128) as u64
}

/// Internal quote builder from an already-discounted merchandise subtotal (Ticket 12 refactor).
fn build_quote(discounted: u64, tax_bps: u64, is_express: bool) -> Quote {
    let shipping = shipping_cost(discounted, is_express);
    let tax = compute_tax(discounted, tax_bps);
    let total = discounted + shipping + tax;
    Quote {
        discounted,
        shipping,
        tax,
        total,
    }
}

/// Ticket 7 — Full Checkout Quote.
pub fn checkout_quote(
    subtotal: u64,
    pct: u64,
    coupon_cents: u64,
    tax_bps: u64,
    is_express: bool,
) -> Quote {
    let discounted = DiscountStack { pct, coupon_cents }.apply(subtotal);
    build_quote(discounted, tax_bps, is_express)
}

/// Ticket 8 — Gift Card Split Payment.
pub fn apply_gift_card(total: u64, gift_balance: u64) -> PaymentSplit {
    let gift_used = total.min(gift_balance);
    let card_charge = total - gift_used;
    let gift_remaining = gift_balance - gift_used;
    PaymentSplit {
        gift_used,
        card_charge,
        gift_remaining,
    }
}

/// Ticket 9a — Loyalty Points Earning (1 point per full $1 charged to card).
pub fn earn_points(card_charge: u64) -> u64 {
    card_charge / 100
}

/// Ticket 9b — Loyalty Points Redemption Cap (1 cent/point, capped at floor(total / 2)).
pub fn redeem_points(total: u64, points: u64) -> u64 {
    points.min(total / 2)
}

/// Ticket 10 — Partial Refund with Cumulative Cap.
pub fn process_refund(
    paid_total: u64,
    already_refunded: u64,
    refund_request: u64,
) -> Result<RefundOut, String> {
    if already_refunded > paid_total {
        return Err("already_refunded exceeds paid_total".to_string());
    }
    if refund_request == 0 {
        return Err("refund_request must be greater than 0".to_string());
    }
    let remaining_before = paid_total - already_refunded;
    if refund_request > remaining_before {
        return Err("refund_request exceeds remaining refundable amount".to_string());
    }
    let new_refunded = already_refunded + refund_request;
    let remaining_refundable = paid_total - new_refunded;
    Ok(RefundOut {
        new_refunded,
        remaining_refundable,
    })
}

/// Ticket 12 — VIP Tiered Discount Percentage.
pub fn vip_discount_pct(subtotal: u64) -> u64 {
    if subtotal >= VIP_TIER_HIGH_THRESHOLD {
        VIP_TIER_HIGH_PCT
    } else if subtotal >= VIP_TIER_MID_THRESHOLD {
        VIP_TIER_MID_PCT
    } else {
        VIP_TIER_BASE_PCT
    }
}

/// Ticket 11 — JSON Checkout Request Trust Boundary (idiomatic serde_json).
pub fn parse_checkout_request_json(raw: &str) -> Result<CheckoutRequest, String> {
    let req: CheckoutRequest =
        serde_json::from_str(raw).map_err(|e| format!("invalid checkout request JSON: {e}"))?;
    if !(MIN_SKU_BYTES..=MAX_SKU_BYTES).contains(&req.sku.len()) {
        return Err("sku byte length must be in 1..=64".to_string());
    }
    if req.unit_cents > MAX_MONEY {
        return Err("unit_cents out of range 0..=1_000_000_000".to_string());
    }
    if !(MIN_QTY..=MAX_QTY).contains(&req.qty) {
        return Err("qty out of range 1..=10_000".to_string());
    }
    if req.pct > MAX_PCT {
        return Err("pct out of range 0..=100".to_string());
    }
    if req.coupon_cents > MAX_MONEY {
        return Err("coupon_cents out of range 0..=1_000_000_000".to_string());
    }
    if req.tax_bps > MAX_TAX_BPS {
        return Err("tax_bps out of range 0..=2_500".to_string());
    }
    Ok(req)
}

/// Ticket 13 — Jurisdiction-Specific Tax Policy.
pub fn jurisdiction_tax_bps(region_code: &str) -> Result<u64, String> {
    match region_code {
        "US-CA" => Ok(825),
        "US-NY" => Ok(888),
        "US-OR" => Ok(0),
        "EU-DE" => Ok(1900),
        _ => Err("unsupported tax jurisdiction".to_string()),
    }
}

/// Ticket 14 — Configurable Discount Ordering.
pub fn apply_discounts_ordered(
    subtotal: u64,
    pct: u64,
    coupon_cents: u64,
    coupon_first: bool,
) -> u64 {
    if coupon_first {
        let after_coupon = apply_fixed_coupon(subtotal, coupon_cents);
        apply_pct_discount(after_coupon, pct)
    } else {
        apply_stacked_discounts(subtotal, pct, coupon_cents)
    }
}

/// Ticket 15 — Buy-One-Get-One (BOGO) Half-Off Promotion.
pub fn bogo_half_off_total(unit_cents: u64, qty: u64) -> u64 {
    let discounted_items = qty / 2;
    let savings_per_item = unit_cents / 2;
    unit_cents * qty - discounted_items * savings_per_item
}

/// Ticket 16 — Proportional Refund Allocation (Card First, Then Gift Card).
pub fn allocate_refund(refund_amount: u64, gift_used: u64, card_charge: u64) -> RefundSplit {
    let _ = gift_used;
    let to_card = refund_amount.min(card_charge);
    let to_gift = refund_amount - to_card;
    RefundSplit { to_card, to_gift }
}

/// Ticket 17 — Idempotent Refund Ledger.
pub fn record_refund_tx(
    seen: &BTreeMap<String, u64>,
    refund_id: &str,
    amount: u64,
) -> Result<BTreeMap<String, u64>, String> {
    if seen.contains_key(refund_id) {
        return Err("duplicate refund_id".to_string());
    }
    let mut updated = seen.clone();
    updated.insert(refund_id.to_string(), amount);
    Ok(updated)
}

/// Ticket 18 — Gift Card Expiration Check.
pub fn validate_gift_card_expiry(expires_at_unix: i64, now_unix: i64) -> Result<bool, String> {
    if expires_at_unix <= now_unix {
        Err("gift card expired".to_string())
    } else {
        Ok(true)
    }
}

/// Ticket 19 — Store Credit Wallet.
pub fn apply_store_credit(total: u64, credit_balance: u64) -> CreditSplit {
    let credit_used = total.min(credit_balance);
    let remaining_due = total - credit_used;
    let credit_after = credit_balance - credit_used;
    CreditSplit {
        credit_used,
        remaining_due,
        credit_after,
    }
}

/// Ticket 20 — Tiered Bulk Quantity Discount.
pub fn bulk_discount_pct(qty: u64) -> u64 {
    if qty >= 100 {
        15
    } else if qty >= 20 {
        10
    } else if qty >= 5 {
        5
    } else {
        0
    }
}

/// Ticket 21 — Restocking Fee on Non-Defective Returns.
pub fn net_return_refund(item_paid: u64, is_defective: bool) -> ReturnCalc {
    let restock_fee = if is_defective {
        0
    } else {
        ((item_paid as u128 * 15) / 100) as u64
    };
    let refund_to_customer = item_paid - restock_fee;
    ReturnCalc {
        restock_fee,
        refund_to_customer,
    }
}

/// Ticket 22 — Promotional Cap on Stacked Savings.
pub fn capped_checkout_discount(subtotal: u64, raw_discount: u64, max_discount_pct: u64) -> u64 {
    let pct_cap = ((subtotal as u128 * max_discount_pct as u128) / 100) as u64;
    raw_discount.min(pct_cap)
}

/// Ticket 23 — Single-Use Coupon Ledger (with Frame Preservation).
pub fn redeem_coupon_once(
    used: &BTreeMap<String, u64>,
    code: &str,
    order_id: u64,
) -> Result<BTreeMap<String, u64>, String> {
    if used.contains_key(code) {
        return Err("coupon already redeemed".to_string());
    }
    let mut updated = used.clone();
    updated.insert(code.to_string(), order_id);
    Ok(updated)
}

/// Ticket 24 — Three-Way Payment Split (store credit -> gift card -> card).
pub fn split_payment_three_way(
    total: u64,
    credit_balance: u64,
    gift_balance: u64,
) -> ThreeWaySplit {
    let credit = apply_store_credit(total, credit_balance);
    let gift = apply_gift_card(credit.remaining_due, gift_balance);
    ThreeWaySplit {
        credit_used: credit.credit_used,
        gift_used: gift.gift_used,
        card_charge: gift.card_charge,
        credit_after: credit.credit_after,
        gift_after: gift.gift_remaining,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ticket1_line_total() {
        assert_eq!(line_total(0, 1), 0);
        assert_eq!(line_total(2_500, 2), 5_000);
        assert_eq!(line_total(100_000, 10_000), 1_000_000_000);
    }

    #[test]
    fn test_ticket2_pct_discount() {
        assert_eq!(apply_pct_discount(10_000, 0), 10_000);
        assert_eq!(apply_pct_discount(10_000, 100), 0);
        assert_eq!(apply_pct_discount(999, 10), 900); // floor(99.9) = 99 -> 999 - 99 = 900
        assert_eq!(apply_pct_discount(1_000_000_000, 33), 670_000_000);
    }

    #[test]
    fn test_ticket3_fixed_coupon() {
        assert_eq!(apply_fixed_coupon(5_000, 500), 4_500);
        assert_eq!(apply_fixed_coupon(5_000, 5_000), 0);
        assert_eq!(apply_fixed_coupon(5_000, 9_999), 0);
        assert_eq!(apply_fixed_coupon(0, 100), 0);
    }

    #[test]
    fn test_ticket4_stacked_discounts_order() {
        // 10000 -> 10% off = 9000 -> minus 500 = 8500
        // (opposite order would be (10000 - 500) * 0.9 = 8550)
        assert_eq!(apply_stacked_discounts(10_000, 10, 500), 8_500);
        assert_eq!(apply_stacked_discounts(1_000, 50, 600), 0);
    }

    #[test]
    fn test_ticket5_shipping_cost() {
        assert_eq!(shipping_cost(0, false), 0);
        assert_eq!(shipping_cost(0, true), 0);
        assert_eq!(shipping_cost(1, true), 1_999);
        assert_eq!(shipping_cost(10_000, true), 1_999);
        assert_eq!(shipping_cost(4_999, false), 799);
        assert_eq!(shipping_cost(5_000, false), 0);
        assert_eq!(shipping_cost(50_000, false), 0);
    }

    #[test]
    fn test_ticket6_compute_tax() {
        assert_eq!(compute_tax(0, 825), 0);
        assert_eq!(compute_tax(10_000, 0), 0);
        assert_eq!(compute_tax(10_000, 825), 825);
        assert_eq!(compute_tax(999, 825), 82); // floor(824175 / 10000) = 82
        assert_eq!(compute_tax(1_000_000_000, 2_500), 250_000_000);
    }

    #[test]
    fn test_ticket7_checkout_quote() {
        // subtotal=5000, 10% -> 4500, coupon 500 -> 4000
        // shipping (standard, < 5000) = 799
        // tax = floor(4000 * 825 / 10000) = 330 (merchandise only, not shipping)
        // total = 4000 + 799 + 330 = 5129
        let q = checkout_quote(5_000, 10, 500, 825, false);
        assert_eq!(
            q,
            Quote {
                discounted: 4_000,
                shipping: 799,
                tax: 330,
                total: 5_129,
            }
        );

        let q_zero = checkout_quote(500, 0, 1_000, 1_000, true);
        assert_eq!(
            q_zero,
            Quote {
                discounted: 0,
                shipping: 0,
                tax: 0,
                total: 0,
            }
        );
    }

    #[test]
    fn test_ticket8_gift_card_split() {
        let s1 = apply_gift_card(5_000, 2_000);
        assert_eq!(
            s1,
            PaymentSplit {
                gift_used: 2_000,
                card_charge: 3_000,
                gift_remaining: 0,
            }
        );
        let s2 = apply_gift_card(5_000, 8_000);
        assert_eq!(
            s2,
            PaymentSplit {
                gift_used: 5_000,
                card_charge: 0,
                gift_remaining: 3_000,
            }
        );
    }

    #[test]
    fn test_ticket9_loyalty_points() {
        assert_eq!(earn_points(0), 0);
        assert_eq!(earn_points(99), 0);
        assert_eq!(earn_points(100), 1);
        assert_eq!(earn_points(3_499), 34);

        assert_eq!(redeem_points(1_001, 10_000), 500); // floor(1001/2) = 500
        assert_eq!(redeem_points(1_000, 300), 300);
        assert_eq!(redeem_points(0, 500), 0);
    }

    #[test]
    fn test_ticket10_process_refund() {
        assert!(process_refund(1_000, 1_001, 1).is_err());
        assert!(process_refund(1_000, 0, 0).is_err());
        assert!(process_refund(1_000, 600, 401).is_err());

        let r1 = process_refund(1_000, 0, 400).unwrap();
        assert_eq!(
            r1,
            RefundOut {
                new_refunded: 400,
                remaining_refundable: 600,
            }
        );
        let r2 = process_refund(1_000, 400, 600).unwrap();
        assert_eq!(
            r2,
            RefundOut {
                new_refunded: 1_000,
                remaining_refundable: 0,
            }
        );
    }

    #[test]
    fn test_ticket11_parse_checkout_request_json() {
        let valid = r#"{
            "sku": "TSHIRT-BLK-M",
            "unit_cents": 2500,
            "qty": 2,
            "pct": 10,
            "coupon_cents": 500,
            "tax_bps": 825,
            "is_express": false
        }"#;
        let req = parse_checkout_request_json(valid).unwrap();
        assert_eq!(
            req,
            CheckoutRequest {
                sku: "TSHIRT-BLK-M".to_string(),
                unit_cents: 2_500,
                qty: 2,
                pct: 10,
                coupon_cents: 500,
                tax_bps: 825,
                is_express: false,
            }
        );

        // Reject float
        assert!(parse_checkout_request_json(
            r#"{"sku":"A","unit_cents":25.0,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}"#
        )
        .is_err());
        // Reject negative
        assert!(parse_checkout_request_json(
            r#"{"sku":"A","unit_cents":-1,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}"#
        )
        .is_err());
        // Reject qty == 0
        assert!(parse_checkout_request_json(
            r#"{"sku":"A","unit_cents":100,"qty":0,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}"#
        )
        .is_err());
        // Reject qty > 10_000
        assert!(parse_checkout_request_json(
            r#"{"sku":"A","unit_cents":100,"qty":10001,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}"#
        )
        .is_err());
        // Reject pct > 100
        assert!(parse_checkout_request_json(
            r#"{"sku":"A","unit_cents":100,"qty":1,"pct":101,"coupon_cents":0,"tax_bps":0,"is_express":false}"#
        )
        .is_err());
        // Reject tax_bps > 2_500
        assert!(parse_checkout_request_json(
            r#"{"sku":"A","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":2501,"is_express":false}"#
        )
        .is_err());
        // Reject empty sku and >64-byte sku
        assert!(parse_checkout_request_json(
            r#"{"sku":"","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}"#
        )
        .is_err());
        let long_sku = format!(
            r#"{{"sku":"{}","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}}"#,
            "x".repeat(65)
        );
        assert!(parse_checkout_request_json(&long_sku).is_err());
        // Reject non-bool is_express
        assert!(parse_checkout_request_json(
            r#"{"sku":"A","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":1}"#
        )
        .is_err());
        // Reject missing field
        assert!(parse_checkout_request_json(
            r#"{"sku":"A","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0}"#
        )
        .is_err());
        // Reject trailing garbage
        assert!(parse_checkout_request_json(
            r#"{"sku":"A","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":true} trailing"#
        )
        .is_err());
    }

    #[test]
    fn test_ticket12_vip_discount_pct() {
        assert_eq!(vip_discount_pct(0), 5);
        assert_eq!(vip_discount_pct(9_999), 5);
        assert_eq!(vip_discount_pct(10_000), 10);
        assert_eq!(vip_discount_pct(19_999), 10);
        assert_eq!(vip_discount_pct(20_000), 20);
        assert_eq!(vip_discount_pct(1_000_000_000), 20);
    }

    #[test]
    fn test_ticket13_jurisdiction_tax_bps() {
        assert_eq!(jurisdiction_tax_bps("US-CA"), Ok(825));
        assert_eq!(jurisdiction_tax_bps("US-NY"), Ok(888));
        assert_eq!(jurisdiction_tax_bps("US-OR"), Ok(0));
        assert_eq!(jurisdiction_tax_bps("EU-DE"), Ok(1900));
        assert_eq!(
            jurisdiction_tax_bps("US-TX"),
            Err("unsupported tax jurisdiction".to_string())
        );
        assert_eq!(
            jurisdiction_tax_bps(""),
            Err("unsupported tax jurisdiction".to_string())
        );
    }

    #[test]
    fn test_ticket14_apply_discounts_ordered() {
        // coupon_first == false: 10000 -> 10% off = 9000 -> minus 500 = 8500
        assert_eq!(apply_discounts_ordered(10_000, 10, 500, false), 8_500);
        assert_eq!(
            apply_discounts_ordered(10_000, 10, 500, false),
            apply_stacked_discounts(10_000, 10, 500)
        );
        // coupon_first == true: 10000 - 500 = 9500 -> 10% off = 8550
        assert_eq!(apply_discounts_ordered(10_000, 10, 500, true), 8_550);
        // Clamped at 0 when coupon >= subtotal
        assert_eq!(apply_discounts_ordered(1_000, 25, 2_000, true), 0);
        assert_eq!(apply_discounts_ordered(1_000, 50, 600, false), 0);
    }

    #[test]
    fn test_ticket15_bogo_half_off_total() {
        assert_eq!(bogo_half_off_total(1_000, 1), 1_000);
        assert_eq!(bogo_half_off_total(1_000, 2), 1_500);
        assert_eq!(bogo_half_off_total(1_000, 3), 2_500);
        assert_eq!(bogo_half_off_total(1_000, 4), 3_000);
        // Odd unit_cents uses floor division for savings_per_item: floor(999/2) = 499
        assert_eq!(bogo_half_off_total(999, 2), 1_499);
        assert_eq!(bogo_half_off_total(0, 5), 0);
    }

    #[test]
    fn test_ticket16_allocate_refund() {
        // Refund fully covered by card
        assert_eq!(
            allocate_refund(2_000, 1_500, 3_000),
            RefundSplit {
                to_card: 2_000,
                to_gift: 0,
            }
        );
        // Refund spans card and gift card
        assert_eq!(
            allocate_refund(4_000, 1_500, 3_000),
            RefundSplit {
                to_card: 3_000,
                to_gift: 1_000,
            }
        );
        // Full refund
        assert_eq!(
            allocate_refund(4_500, 1_500, 3_000),
            RefundSplit {
                to_card: 3_000,
                to_gift: 1_500,
            }
        );
        // Zero card charge -> all to gift
        assert_eq!(
            allocate_refund(500, 1_000, 0),
            RefundSplit {
                to_card: 0,
                to_gift: 500,
            }
        );
    }

    #[test]
    fn test_ticket17_record_refund_tx() {
        let seen = BTreeMap::new();
        let seen1 = record_refund_tx(&seen, "ref-001", 500).unwrap();
        assert!(seen.is_empty()); // original map untouched
        assert_eq!(seen1.get("ref-001"), Some(&500));

        // Duplicate refund_id rejected
        assert_eq!(
            record_refund_tx(&seen1, "ref-001", 500),
            Err("duplicate refund_id".to_string())
        );
        assert_eq!(
            record_refund_tx(&seen1, "ref-001", 999),
            Err("duplicate refund_id".to_string())
        );

        // Distinct refund_id succeeds
        let seen2 = record_refund_tx(&seen1, "ref-002", 1_200).unwrap();
        assert_eq!(seen2.len(), 2);
        assert_eq!(seen2.get("ref-001"), Some(&500));
        assert_eq!(seen2.get("ref-002"), Some(&1_200));
    }

    #[test]
    fn test_ticket18_validate_gift_card_expiry() {
        assert_eq!(validate_gift_card_expiry(1_700_000_001, 1_700_000_000), Ok(true));
        assert_eq!(
            validate_gift_card_expiry(1_700_000_000, 1_700_000_000),
            Err("gift card expired".to_string())
        );
        assert_eq!(
            validate_gift_card_expiry(1_699_999_999, 1_700_000_000),
            Err("gift card expired".to_string())
        );
        assert_eq!(
            validate_gift_card_expiry(-10, 0),
            Err("gift card expired".to_string())
        );
        assert_eq!(validate_gift_card_expiry(0, -1), Ok(true));
    }

    #[test]
    fn test_ticket19_apply_store_credit() {
        let s1 = apply_store_credit(5_000, 2_000);
        assert_eq!(
            s1,
            CreditSplit {
                credit_used: 2_000,
                remaining_due: 3_000,
                credit_after: 0,
            }
        );
        assert_eq!(s1.credit_used + s1.remaining_due, 5_000);
        assert_eq!(s1.credit_used + s1.credit_after, 2_000);

        let s2 = apply_store_credit(5_000, 8_000);
        assert_eq!(
            s2,
            CreditSplit {
                credit_used: 5_000,
                remaining_due: 0,
                credit_after: 3_000,
            }
        );
        assert_eq!(s2.credit_used + s2.remaining_due, 5_000);
        assert_eq!(s2.credit_used + s2.credit_after, 8_000);

        let s3 = apply_store_credit(0, 1_500);
        assert_eq!(
            s3,
            CreditSplit {
                credit_used: 0,
                remaining_due: 0,
                credit_after: 1_500,
            }
        );

        let s4 = apply_store_credit(3_000, 3_000);
        assert_eq!(
            s4,
            CreditSplit {
                credit_used: 3_000,
                remaining_due: 0,
                credit_after: 0,
            }
        );
    }

    #[test]
    fn test_ticket20_bulk_discount_pct() {
        assert_eq!(bulk_discount_pct(0), 0);
        assert_eq!(bulk_discount_pct(1), 0);
        assert_eq!(bulk_discount_pct(4), 0);
        assert_eq!(bulk_discount_pct(5), 5);
        assert_eq!(bulk_discount_pct(19), 5);
        assert_eq!(bulk_discount_pct(20), 10);
        assert_eq!(bulk_discount_pct(99), 10);
        assert_eq!(bulk_discount_pct(100), 15);
        assert_eq!(bulk_discount_pct(10_000), 15);
    }

    #[test]
    fn test_ticket21_net_return_refund() {
        let r_def = net_return_refund(10_000, true);
        assert_eq!(
            r_def,
            ReturnCalc {
                restock_fee: 0,
                refund_to_customer: 10_000,
            }
        );
        assert_eq!(r_def.restock_fee + r_def.refund_to_customer, 10_000);

        let r_nondef = net_return_refund(10_000, false);
        assert_eq!(
            r_nondef,
            ReturnCalc {
                restock_fee: 1_500,
                refund_to_customer: 8_500,
            }
        );
        assert_eq!(r_nondef.restock_fee + r_nondef.refund_to_customer, 10_000);

        // Floor division: floor(999 * 15 / 100) = floor(149.85) = 149
        let r_floor = net_return_refund(999, false);
        assert_eq!(
            r_floor,
            ReturnCalc {
                restock_fee: 149,
                refund_to_customer: 850,
            }
        );
        assert_eq!(r_floor.restock_fee + r_floor.refund_to_customer, 999);

        let r_zero = net_return_refund(0, false);
        assert_eq!(
            r_zero,
            ReturnCalc {
                restock_fee: 0,
                refund_to_customer: 0,
            }
        );
    }

    #[test]
    fn test_ticket22_capped_checkout_discount() {
        // Below cap: returns raw_discount
        assert_eq!(capped_checkout_discount(10_000, 1_500, 30), 1_500);
        // Above cap: clamped to pct_cap = 3_000
        assert_eq!(capped_checkout_discount(10_000, 4_500, 30), 3_000);
        // Floor division: floor(999 * 25 / 100) = 249
        assert_eq!(capped_checkout_discount(999, 500, 25), 249);
        // Zero cap or zero subtotal
        assert_eq!(capped_checkout_discount(10_000, 500, 0), 0);
        assert_eq!(capped_checkout_discount(0, 500, 50), 0);
        // 100% cap: bounded by subtotal
        assert_eq!(capped_checkout_discount(10_000, 15_000, 100), 10_000);
    }

    #[test]
    fn test_ticket23_redeem_coupon_once() {
        let used = BTreeMap::new();
        let used1 = redeem_coupon_once(&used, "WELCOME10", 101).unwrap();
        assert!(used.is_empty()); // original map untouched
        assert_eq!(used1.get("WELCOME10"), Some(&101));

        // Duplicate code rejected regardless of order_id
        assert_eq!(
            redeem_coupon_once(&used1, "WELCOME10", 101),
            Err("coupon already redeemed".to_string())
        );
        assert_eq!(
            redeem_coupon_once(&used1, "WELCOME10", 202),
            Err("coupon already redeemed".to_string())
        );

        // Distinct code preserves all existing entries
        let used2 = redeem_coupon_once(&used1, "SUMMER20", 202).unwrap();
        assert_eq!(used2.len(), 2);
        assert_eq!(used2.get("WELCOME10"), Some(&101));
        assert_eq!(used2.get("SUMMER20"), Some(&202));
    }

    #[test]
    fn test_ticket24_split_payment_three_way() {
        // Uses all credit, all gift, remainder on card
        let s1 = split_payment_three_way(10_000, 3_000, 2_500);
        assert_eq!(
            s1,
            ThreeWaySplit {
                credit_used: 3_000,
                gift_used: 2_500,
                card_charge: 4_500,
                credit_after: 0,
                gift_after: 0,
            }
        );
        assert_eq!(s1.credit_used + s1.gift_used + s1.card_charge, 10_000);
        assert_eq!(s1.credit_used + s1.credit_after, 3_000);
        assert_eq!(s1.gift_used + s1.gift_after, 2_500);

        // Credit covers everything -> gift untouched, card 0
        let s2 = split_payment_three_way(4_000, 6_000, 2_000);
        assert_eq!(
            s2,
            ThreeWaySplit {
                credit_used: 4_000,
                gift_used: 0,
                card_charge: 0,
                credit_after: 2_000,
                gift_after: 2_000,
            }
        );

        // Credit partial, gift covers the rest -> card 0
        let s3 = split_payment_three_way(5_000, 2_000, 4_000);
        assert_eq!(
            s3,
            ThreeWaySplit {
                credit_used: 2_000,
                gift_used: 3_000,
                card_charge: 0,
                credit_after: 0,
                gift_after: 1_000,
            }
        );

        // Zero total
        let s4 = split_payment_three_way(0, 1_000, 500);
        assert_eq!(
            s4,
            ThreeWaySplit {
                credit_used: 0,
                gift_used: 0,
                card_charge: 0,
                credit_after: 1_000,
                gift_after: 500,
            }
        );
    }
}
