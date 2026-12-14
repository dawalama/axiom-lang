//! E-Commerce Checkout & Loyalty Cart Engine (Tickets 1–12).
//!
//! All monetary values are integer cents (`0..=1_000_000_000`).
//! All divisions use integer floor division.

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

#[derive(Debug, Clone, PartialEq, Eq)]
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

/// Ticket 11 — JSON Checkout Request Trust Boundary.
pub fn parse_checkout_request_json(raw: &str) -> Result<CheckoutRequest, String> {
    let mut parser = JsonParser::new(raw);
    parser.skip_ws();
    parser.expect_byte(b'{')?;
    parser.skip_ws();

    let mut sku: Option<String> = None;
    let mut unit_cents: Option<u64> = None;
    let mut qty: Option<u64> = None;
    let mut pct: Option<u64> = None;
    let mut coupon_cents: Option<u64> = None;
    let mut tax_bps: Option<u64> = None;
    let mut is_express: Option<bool> = None;

    if parser.peek() != Some(b'}') {
        loop {
            parser.skip_ws();
            let key = parser.parse_string()?;
            parser.skip_ws();
            parser.expect_byte(b':')?;
            parser.skip_ws();

            match key.as_str() {
                "sku" => {
                    if sku.is_some() {
                        return Err("duplicate field: sku".to_string());
                    }
                    let val = parser.parse_string()?;
                    if !(MIN_SKU_BYTES..=MAX_SKU_BYTES).contains(&val.len()) {
                        return Err("sku byte length must be in 1..=64".to_string());
                    }
                    sku = Some(val);
                }
                "unit_cents" => {
                    if unit_cents.is_some() {
                        return Err("duplicate field: unit_cents".to_string());
                    }
                    let val = parser.parse_u64_strict("unit_cents")?;
                    if val > MAX_MONEY {
                        return Err("unit_cents out of range 0..=1_000_000_000".to_string());
                    }
                    unit_cents = Some(val);
                }
                "qty" => {
                    if qty.is_some() {
                        return Err("duplicate field: qty".to_string());
                    }
                    let val = parser.parse_u64_strict("qty")?;
                    if !(MIN_QTY..=MAX_QTY).contains(&val) {
                        return Err("qty out of range 1..=10_000".to_string());
                    }
                    qty = Some(val);
                }
                "pct" => {
                    if pct.is_some() {
                        return Err("duplicate field: pct".to_string());
                    }
                    let val = parser.parse_u64_strict("pct")?;
                    if val > MAX_PCT {
                        return Err("pct out of range 0..=100".to_string());
                    }
                    pct = Some(val);
                }
                "coupon_cents" => {
                    if coupon_cents.is_some() {
                        return Err("duplicate field: coupon_cents".to_string());
                    }
                    let val = parser.parse_u64_strict("coupon_cents")?;
                    if val > MAX_MONEY {
                        return Err("coupon_cents out of range 0..=1_000_000_000".to_string());
                    }
                    coupon_cents = Some(val);
                }
                "tax_bps" => {
                    if tax_bps.is_some() {
                        return Err("duplicate field: tax_bps".to_string());
                    }
                    let val = parser.parse_u64_strict("tax_bps")?;
                    if val > MAX_TAX_BPS {
                        return Err("tax_bps out of range 0..=2_500".to_string());
                    }
                    tax_bps = Some(val);
                }
                "is_express" => {
                    if is_express.is_some() {
                        return Err("duplicate field: is_express".to_string());
                    }
                    let val = parser.parse_bool("is_express")?;
                    is_express = Some(val);
                }
                _ => {
                    parser.skip_value()?;
                }
            }

            parser.skip_ws();
            match parser.peek() {
                Some(b',') => {
                    parser.pos += 1;
                }
                Some(b'}') => break,
                _ => return Err("expected ',' or '}' in JSON object".to_string()),
            }
        }
    }

    parser.expect_byte(b'}')?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err("unexpected trailing characters after JSON object".to_string());
    }

    Ok(CheckoutRequest {
        sku: sku.ok_or_else(|| "missing required field: sku".to_string())?,
        unit_cents: unit_cents.ok_or_else(|| "missing required field: unit_cents".to_string())?,
        qty: qty.ok_or_else(|| "missing required field: qty".to_string())?,
        pct: pct.ok_or_else(|| "missing required field: pct".to_string())?,
        coupon_cents: coupon_cents
            .ok_or_else(|| "missing required field: coupon_cents".to_string())?,
        tax_bps: tax_bps.ok_or_else(|| "missing required field: tax_bps".to_string())?,
        is_express: is_express.ok_or_else(|| "missing required field: is_express".to_string())?,
    })
}

/// Minimal strict RFC 8259 JSON parser (no external dependencies).
struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), String> {
        match self.peek() {
            Some(b) if b == expected => {
                self.pos += 1;
                Ok(())
            }
            _ => Err(format!("expected '{}'", expected as char)),
        }
    }

    fn parse_bool(&mut self, field: &str) -> Result<bool, String> {
        if self.bytes[self.pos..].starts_with(b"true") {
            self.pos += 4;
            Ok(true)
        } else if self.bytes[self.pos..].starts_with(b"false") {
            self.pos += 5;
            Ok(false)
        } else {
            Err(format!("field '{field}' must be a boolean"))
        }
    }

    /// Parses a strictly non-negative JSON integer (no sign, no decimal point, no exponent).
    fn parse_u64_strict(&mut self, field: &str) -> Result<u64, String> {
        let start = self.pos;
        let first = self
            .peek()
            .ok_or_else(|| format!("field '{field}' expected integer"))?;
        if !first.is_ascii_digit() {
            return Err(format!("field '{field}' must be a non-negative integer"));
        }
        if first == b'0' {
            self.pos += 1;
            if let Some(next) = self.peek() {
                if next.is_ascii_digit() || matches!(next, b'.' | b'e' | b'E') {
                    return Err(format!("field '{field}' must be a valid integer"));
                }
            }
            return Ok(0);
        }

        let mut acc: u64 = 0;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                acc = acc
                    .checked_mul(10)
                    .and_then(|v| v.checked_add((b - b'0') as u64))
                    .ok_or_else(|| format!("field '{field}' integer overflow"))?;
                self.pos += 1;
            } else if matches!(b, b'.' | b'e' | b'E') {
                return Err(format!("field '{field}' must be an integer, not a float"));
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(format!("field '{field}' expected integer"));
        }
        Ok(acc)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = self
                        .peek()
                        .ok_or_else(|| "unterminated string escape".to_string())?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            let ch = if (0xD800..=0xDBFF).contains(&code) {
                                if !self.bytes[self.pos..].starts_with(b"\\u") {
                                    return Err("unpaired high surrogate in string".to_string());
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("invalid low surrogate in string".to_string());
                                }
                                let combined = 0x10000
                                    + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                char::from_u32(combined)
                                    .ok_or_else(|| "invalid unicode scalar".to_string())?
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                return Err("unpaired low surrogate in string".to_string());
                            } else {
                                char::from_u32(code as u32)
                                    .ok_or_else(|| "invalid unicode scalar".to_string())?
                            };
                            out.push(ch);
                        }
                        _ => return Err("invalid escape sequence in string".to_string()),
                    }
                }
                0x00..=0x1F => {
                    return Err("unescaped control character in string".to_string());
                }
                _ => {
                    let s = std::str::from_utf8(&self.bytes[self.pos..])
                        .map_err(|_| "invalid UTF-8 in string".to_string())?;
                    let ch = s.chars().next().unwrap();
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err("incomplete \\uXXXX escape".to_string());
        }
        let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| "invalid \\uXXXX escape".to_string())?;
        self.pos += 4;
        u16::from_str_radix(hex, 16).map_err(|_| "invalid hex digits in \\uXXXX escape".to_string())
    }

    fn skip_value(&mut self) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => {
                let _ = self.parse_string()?;
                Ok(())
            }
            Some(b'{') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_ws();
                    let _ = self.parse_string()?;
                    self.skip_ws();
                    self.expect_byte(b':')?;
                    self.skip_value()?;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err("invalid nested object".to_string()),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_value()?;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err("invalid nested array".to_string()),
                    }
                }
            }
            Some(b't') if self.bytes[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Ok(())
            }
            Some(b'f') if self.bytes[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Ok(())
            }
            Some(b'n') if self.bytes[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Ok(())
            }
            Some(b'-') | Some(b'0'..=b'9') => self.skip_number(),
            _ => Err("invalid JSON value".to_string()),
        }
    }

    fn skip_number(&mut self) -> Result<(), String> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err("invalid JSON number".to_string()),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("invalid JSON number fraction".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("invalid JSON number exponent".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Ok(())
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
}
