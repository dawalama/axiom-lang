#![forbid(unsafe_code)]
#![allow(dead_code, unused_variables, unused_mut, unused_parens, non_snake_case, clippy::all)]

pub type Money = u64;

pub type OrderTotal = u64;

pub type Qty = u64;

pub type Pct = u64;

pub type TaxBps = u64;

pub type Sku = String;

#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pub discounted: u64,
    pub shipping: u64,
    pub tax: u64,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaymentSplit {
    pub gift_used: u64,
    pub card_charge: u64,
    pub gift_remaining: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefundOut {
    pub new_refunded: u64,
    pub remaining_refundable: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefundSplit {
    pub to_card: u64,
    pub to_gift: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckoutOutcome {
    pub quote: Quote,
    pub payment: PaymentSplit,
    pub points_earned: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreditSplit {
    pub credit_used: u64,
    pub remaining_due: u64,
    pub credit_after: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReturnCalc {
    pub restock_fee: u64,
    pub refund_to_customer: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThreeWaySplit {
    pub credit_used: u64,
    pub gift_used: u64,
    pub card_charge: u64,
    pub credit_after: u64,
    pub gift_after: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckoutRequest {
    pub sku: String,
    pub unit_cents: u64,
    pub qty: u64,
    pub pct: u64,
    pub coupon_cents: u64,
    pub tax_bps: u64,
    pub is_express: bool,
}

impl CheckoutRequest {
    pub fn parse_json_value(value: &axiom_rt::json::JsonValue) -> Result<Self, axiom_rt::BoundaryErr> {
        let sku: String = { let __val = axiom_rt::json::as_str(axiom_rt::json::get_field(value, "sku")?, "sku")?; if !(((axiom_rt::utf8_len(&__val) >= 1u64) && (axiom_rt::utf8_len(&__val) <= 64u64))) { return Err(axiom_rt::BoundaryErr::new("field `sku` violates refinement `utf8_len(self) >= 1 and utf8_len(self) <= 64`")); } __val };
        let unit_cents: u64 = { let __val = axiom_rt::json::as_u64(axiom_rt::json::get_field(value, "unit_cents")?, "unit_cents")?; if !((__val <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("field `unit_cents` violates refinement `self <= 1000000000`")); } __val };
        let qty: u64 = { let __val = axiom_rt::json::as_u64(axiom_rt::json::get_field(value, "qty")?, "qty")?; if !(((__val >= 1u64) && (__val <= 10000u64))) { return Err(axiom_rt::BoundaryErr::new("field `qty` violates refinement `self >= 1 and self <= 10000`")); } __val };
        let pct: u64 = { let __val = axiom_rt::json::as_u64(axiom_rt::json::get_field(value, "pct")?, "pct")?; if !((__val <= 100u64)) { return Err(axiom_rt::BoundaryErr::new("field `pct` violates refinement `self <= 100`")); } __val };
        let coupon_cents: u64 = { let __val = axiom_rt::json::as_u64(axiom_rt::json::get_field(value, "coupon_cents")?, "coupon_cents")?; if !((__val <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("field `coupon_cents` violates refinement `self <= 1000000000`")); } __val };
        let tax_bps: u64 = { let __val = axiom_rt::json::as_u64(axiom_rt::json::get_field(value, "tax_bps")?, "tax_bps")?; if !((__val <= 2500u64)) { return Err(axiom_rt::BoundaryErr::new("field `tax_bps` violates refinement `self <= 2500`")); } __val };
        let is_express: bool = axiom_rt::json::as_bool(axiom_rt::json::get_field(value, "is_express")?, "is_express")?;
        let __out = CheckoutRequest { sku: sku, unit_cents: unit_cents, qty: qty, pct: pct, coupon_cents: coupon_cents, tax_bps: tax_bps, is_express: is_express };
        if !((axiom_rt::mul_u64(__out.unit_cents, __out.qty) <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("struct `CheckoutRequest` violates invariant `self.unit_cents * self.qty <= 1000000000`")); }
        Ok(__out)
    }

    pub fn parse_json(raw: &[u8]) -> Result<Self, axiom_rt::BoundaryErr> {
        let value = axiom_rt::json::parse(raw)?;
        Self::parse_json_value(&value)
    }

    pub fn to_json_value(&self) -> axiom_rt::json::JsonValue {
        let mut __map = axiom_rt::json::JsonMap::new();
        __map.insert("sku".to_string(), axiom_rt::json::JsonValue::from(self.sku.clone()));
        __map.insert("unit_cents".to_string(), axiom_rt::json::JsonValue::from(self.unit_cents as u64));
        __map.insert("qty".to_string(), axiom_rt::json::JsonValue::from(self.qty as u64));
        __map.insert("pct".to_string(), axiom_rt::json::JsonValue::from(self.pct as u64));
        __map.insert("coupon_cents".to_string(), axiom_rt::json::JsonValue::from(self.coupon_cents as u64));
        __map.insert("tax_bps".to_string(), axiom_rt::json::JsonValue::from(self.tax_bps as u64));
        __map.insert("is_express".to_string(), axiom_rt::json::JsonValue::from(self.is_express));
        axiom_rt::json::JsonValue::Object(__map)
    }

    pub fn to_json(&self) -> String {
        axiom_rt::json::to_string(&self.to_json_value())
    }
}

pub fn CheckoutRequest_parse_json(raw: Vec<u8>) -> Result<CheckoutRequest, String> {
    CheckoutRequest::parse_json(&raw).map_err(|error| error.message)
}

pub fn CheckoutRequest_to_json(val: CheckoutRequest) -> String {
    val.to_json()
}

pub fn line_total(unit_cents: u64, qty: u64) -> u64 {
    assert!((unit_cents <= 1000000000u64), "Axiom boundary precondition violated in `line_total`: parameter `unit_cents` violates refinement `self <= 1000000000`");
    assert!(((qty >= 1u64) && (qty <= 10000u64)), "Axiom boundary precondition violated in `line_total`: parameter `qty` violates refinement `self >= 1 and self <= 10000`");
    assert!((axiom_rt::mul_u64(unit_cents, qty) <= 1000000000u64), "Axiom boundary precondition violated in `line_total`: requires `unit_cents * qty <= 1000000000`");
    return axiom_rt::mul_u64(unit_cents, qty);
}

pub fn line_total_checked(unit_cents: u64, qty: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((unit_cents <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `line_total`: parameter `unit_cents` violates refinement `self <= 1000000000`")); }
    if !(((qty >= 1u64) && (qty <= 10000u64))) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `line_total`: parameter `qty` violates refinement `self >= 1 and self <= 10000`")); }
    if !((axiom_rt::mul_u64(unit_cents, qty) <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `line_total`: requires `unit_cents * qty <= 1000000000`")); }
    Ok(line_total(unit_cents, qty))
}

pub fn apply_pct_discount(subtotal: u64, pct: u64) -> u64 {
    assert!((subtotal <= 1000000000u64), "Axiom boundary precondition violated in `apply_pct_discount`: parameter `subtotal` violates refinement `self <= 1000000000`");
    assert!((pct <= 100u64), "Axiom boundary precondition violated in `apply_pct_discount`: parameter `pct` violates refinement `self <= 100`");
    let mut discount: u64 = axiom_rt::div_u64((axiom_rt::mul_u64(subtotal, pct)), 100u64);
    return axiom_rt::sub_u64(subtotal, discount);
}

pub fn apply_pct_discount_checked(subtotal: u64, pct: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((subtotal <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_pct_discount`: parameter `subtotal` violates refinement `self <= 1000000000`")); }
    if !((pct <= 100u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_pct_discount`: parameter `pct` violates refinement `self <= 100`")); }
    Ok(apply_pct_discount(subtotal, pct))
}

pub fn apply_fixed_coupon(subtotal: u64, coupon_cents: u64) -> u64 {
    assert!((subtotal <= 1000000000u64), "Axiom boundary precondition violated in `apply_fixed_coupon`: parameter `subtotal` violates refinement `self <= 1000000000`");
    assert!((coupon_cents <= 1000000000u64), "Axiom boundary precondition violated in `apply_fixed_coupon`: parameter `coupon_cents` violates refinement `self <= 1000000000`");
    if (coupon_cents >= subtotal) {
        return 0u64;
    } else {
        return axiom_rt::sub_u64(subtotal, coupon_cents);
    }
}

pub fn apply_fixed_coupon_checked(subtotal: u64, coupon_cents: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((subtotal <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_fixed_coupon`: parameter `subtotal` violates refinement `self <= 1000000000`")); }
    if !((coupon_cents <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_fixed_coupon`: parameter `coupon_cents` violates refinement `self <= 1000000000`")); }
    Ok(apply_fixed_coupon(subtotal, coupon_cents))
}

pub fn apply_stacked_discounts(subtotal: u64, pct: u64, coupon_cents: u64) -> u64 {
    assert!((subtotal <= 1000000000u64), "Axiom boundary precondition violated in `apply_stacked_discounts`: parameter `subtotal` violates refinement `self <= 1000000000`");
    assert!((pct <= 100u64), "Axiom boundary precondition violated in `apply_stacked_discounts`: parameter `pct` violates refinement `self <= 100`");
    assert!((coupon_cents <= 1000000000u64), "Axiom boundary precondition violated in `apply_stacked_discounts`: parameter `coupon_cents` violates refinement `self <= 1000000000`");
    let mut pct_savings: u64 = axiom_rt::div_u64((axiom_rt::mul_u64(subtotal, pct)), 100u64);
    let mut after_pct: u64 = axiom_rt::sub_u64(subtotal, pct_savings);
    if (coupon_cents >= after_pct) {
        return 0u64;
    } else {
        return axiom_rt::sub_u64(after_pct, coupon_cents);
    }
}

pub fn apply_stacked_discounts_checked(subtotal: u64, pct: u64, coupon_cents: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((subtotal <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_stacked_discounts`: parameter `subtotal` violates refinement `self <= 1000000000`")); }
    if !((pct <= 100u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_stacked_discounts`: parameter `pct` violates refinement `self <= 100`")); }
    if !((coupon_cents <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_stacked_discounts`: parameter `coupon_cents` violates refinement `self <= 1000000000`")); }
    Ok(apply_stacked_discounts(subtotal, pct, coupon_cents))
}

pub fn shipping_cost(discounted_subtotal: u64, is_express: bool) -> u64 {
    assert!((discounted_subtotal <= 1000000000u64), "Axiom boundary precondition violated in `shipping_cost`: parameter `discounted_subtotal` violates refinement `self <= 1000000000`");
    if (discounted_subtotal == 0u64) {
        return 0u64;
    } else {
        if is_express {
            return 1999u64;
        } else {
            if (discounted_subtotal >= 5000u64) {
                return 0u64;
            } else {
                return 799u64;
            }
        }
    }
}

pub fn shipping_cost_checked(discounted_subtotal: u64, is_express: bool) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((discounted_subtotal <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `shipping_cost`: parameter `discounted_subtotal` violates refinement `self <= 1000000000`")); }
    Ok(shipping_cost(discounted_subtotal, is_express))
}

pub fn compute_tax(taxable_amount: u64, tax_bps: u64) -> u64 {
    assert!((taxable_amount <= 1000000000u64), "Axiom boundary precondition violated in `compute_tax`: parameter `taxable_amount` violates refinement `self <= 1000000000`");
    assert!((tax_bps <= 2500u64), "Axiom boundary precondition violated in `compute_tax`: parameter `tax_bps` violates refinement `self <= 2500`");
    return axiom_rt::div_u64((axiom_rt::mul_u64(taxable_amount, tax_bps)), 10000u64);
}

pub fn compute_tax_checked(taxable_amount: u64, tax_bps: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((taxable_amount <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `compute_tax`: parameter `taxable_amount` violates refinement `self <= 1000000000`")); }
    if !((tax_bps <= 2500u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `compute_tax`: parameter `tax_bps` violates refinement `self <= 2500`")); }
    Ok(compute_tax(taxable_amount, tax_bps))
}

pub fn assemble_quote(discounted: u64, tax_bps: u64, is_express: bool) -> Quote {
    assert!((discounted <= 1000000000u64), "Axiom boundary precondition violated in `assemble_quote`: parameter `discounted` violates refinement `self <= 1000000000`");
    assert!((tax_bps <= 2500u64), "Axiom boundary precondition violated in `assemble_quote`: parameter `tax_bps` violates refinement `self <= 2500`");
    let mut shipping: u64 = shipping_cost(discounted, is_express);
    let mut tax: u64 = compute_tax(discounted, tax_bps);
    return Quote { discounted: discounted, shipping: shipping, tax: tax, total: axiom_rt::add_u64(axiom_rt::add_u64(discounted, shipping), tax) };
}

pub fn assemble_quote_checked(discounted: u64, tax_bps: u64, is_express: bool) -> Result<Quote, axiom_rt::BoundaryErr> {
    if !((discounted <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `assemble_quote`: parameter `discounted` violates refinement `self <= 1000000000`")); }
    if !((tax_bps <= 2500u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `assemble_quote`: parameter `tax_bps` violates refinement `self <= 2500`")); }
    Ok(assemble_quote(discounted, tax_bps, is_express))
}

pub fn checkout_quote(subtotal: u64, pct: u64, coupon_cents: u64, tax_bps: u64, is_express: bool) -> Quote {
    assert!((subtotal <= 1000000000u64), "Axiom boundary precondition violated in `checkout_quote`: parameter `subtotal` violates refinement `self <= 1000000000`");
    assert!((pct <= 100u64), "Axiom boundary precondition violated in `checkout_quote`: parameter `pct` violates refinement `self <= 100`");
    assert!((coupon_cents <= 1000000000u64), "Axiom boundary precondition violated in `checkout_quote`: parameter `coupon_cents` violates refinement `self <= 1000000000`");
    assert!((tax_bps <= 2500u64), "Axiom boundary precondition violated in `checkout_quote`: parameter `tax_bps` violates refinement `self <= 2500`");
    let mut discounted: u64 = apply_stacked_discounts(subtotal, pct, coupon_cents);
    return assemble_quote(discounted, tax_bps, is_express);
}

pub fn checkout_quote_checked(subtotal: u64, pct: u64, coupon_cents: u64, tax_bps: u64, is_express: bool) -> Result<Quote, axiom_rt::BoundaryErr> {
    if !((subtotal <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `checkout_quote`: parameter `subtotal` violates refinement `self <= 1000000000`")); }
    if !((pct <= 100u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `checkout_quote`: parameter `pct` violates refinement `self <= 100`")); }
    if !((coupon_cents <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `checkout_quote`: parameter `coupon_cents` violates refinement `self <= 1000000000`")); }
    if !((tax_bps <= 2500u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `checkout_quote`: parameter `tax_bps` violates refinement `self <= 2500`")); }
    Ok(checkout_quote(subtotal, pct, coupon_cents, tax_bps, is_express))
}

pub fn apply_gift_card(total: u64, gift_balance: u64) -> PaymentSplit {
    assert!((total <= 2000000000u64), "Axiom boundary precondition violated in `apply_gift_card`: parameter `total` violates refinement `self <= 2000000000`");
    assert!((gift_balance <= 1000000000u64), "Axiom boundary precondition violated in `apply_gift_card`: parameter `gift_balance` violates refinement `self <= 1000000000`");
    if (total <= gift_balance) {
        return PaymentSplit { gift_used: total, card_charge: 0u64, gift_remaining: axiom_rt::sub_u64(gift_balance, total) };
    } else {
        return PaymentSplit { gift_used: gift_balance, card_charge: axiom_rt::sub_u64(total, gift_balance), gift_remaining: 0u64 };
    }
}

pub fn apply_gift_card_checked(total: u64, gift_balance: u64) -> Result<PaymentSplit, axiom_rt::BoundaryErr> {
    if !((total <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_gift_card`: parameter `total` violates refinement `self <= 2000000000`")); }
    if !((gift_balance <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_gift_card`: parameter `gift_balance` violates refinement `self <= 1000000000`")); }
    Ok(apply_gift_card(total, gift_balance))
}

pub fn earn_points(card_charge: u64) -> u64 {
    assert!((card_charge <= 2000000000u64), "Axiom boundary precondition violated in `earn_points`: parameter `card_charge` violates refinement `self <= 2000000000`");
    return axiom_rt::div_u64(card_charge, 100u64);
}

pub fn earn_points_checked(card_charge: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((card_charge <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `earn_points`: parameter `card_charge` violates refinement `self <= 2000000000`")); }
    Ok(earn_points(card_charge))
}

pub fn redeem_points(total: u64, points: u64) -> u64 {
    assert!((total <= 2000000000u64), "Axiom boundary precondition violated in `redeem_points`: parameter `total` violates refinement `self <= 2000000000`");
    let mut max_redeem: u64 = axiom_rt::div_u64(total, 2u64);
    if (points <= max_redeem) {
        return points;
    } else {
        return max_redeem;
    }
}

pub fn redeem_points_checked(total: u64, points: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((total <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `redeem_points`: parameter `total` violates refinement `self <= 2000000000`")); }
    Ok(redeem_points(total, points))
}

pub fn process_refund(paid_total: u64, already_refunded: u64, refund_request: u64) -> Result<RefundOut, String> {
    assert!((paid_total <= 2000000000u64), "Axiom boundary precondition violated in `process_refund`: parameter `paid_total` violates refinement `self <= 2000000000`");
    assert!((already_refunded <= 2000000000u64), "Axiom boundary precondition violated in `process_refund`: parameter `already_refunded` violates refinement `self <= 2000000000`");
    assert!((refund_request <= 2000000000u64), "Axiom boundary precondition violated in `process_refund`: parameter `refund_request` violates refinement `self <= 2000000000`");
    if (already_refunded > paid_total) {
        return Err("already_refunded exceeds paid_total".to_string());
    }
    if (refund_request == 0u64) {
        return Err("refund_request must be positive".to_string());
    }
    let mut remaining: u64 = axiom_rt::sub_u64(paid_total, already_refunded);
    if (refund_request > remaining) {
        return Err("refund_request exceeds remaining refundable amount".to_string());
    }
    let mut new_refunded: u64 = axiom_rt::add_u64(already_refunded, refund_request);
    let mut remaining_refundable: u64 = axiom_rt::sub_u64(paid_total, new_refunded);
    return Ok(RefundOut { new_refunded: new_refunded, remaining_refundable: remaining_refundable });
}

pub fn process_refund_checked(paid_total: u64, already_refunded: u64, refund_request: u64) -> Result<Result<RefundOut, String>, axiom_rt::BoundaryErr> {
    if !((paid_total <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `process_refund`: parameter `paid_total` violates refinement `self <= 2000000000`")); }
    if !((already_refunded <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `process_refund`: parameter `already_refunded` violates refinement `self <= 2000000000`")); }
    if !((refund_request <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `process_refund`: parameter `refund_request` violates refinement `self <= 2000000000`")); }
    Ok(process_refund(paid_total, already_refunded, refund_request))
}

pub fn execute_checkout(raw: Vec<u8>, gift_balance: u64) -> Result<CheckoutOutcome, String> {
    assert!((gift_balance <= 1000000000u64), "Axiom boundary precondition violated in `execute_checkout`: parameter `gift_balance` violates refinement `self <= 1000000000`");
    let mut req: CheckoutRequest = (CheckoutRequest_parse_json(raw.clone())?);
    let mut subtotal: u64 = line_total(req.clone().unit_cents, req.clone().qty);
    let mut quote: Quote = checkout_quote(subtotal, req.clone().pct, req.clone().coupon_cents, req.clone().tax_bps, req.clone().is_express);
    let mut payment: PaymentSplit = apply_gift_card(quote.clone().total, gift_balance);
    let mut points: u64 = earn_points(payment.clone().card_charge);
    return Ok(CheckoutOutcome { quote: quote.clone(), payment: payment.clone(), points_earned: points });
}

pub fn execute_checkout_checked(raw: Vec<u8>, gift_balance: u64) -> Result<Result<CheckoutOutcome, String>, axiom_rt::BoundaryErr> {
    if !((gift_balance <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `execute_checkout`: parameter `gift_balance` violates refinement `self <= 1000000000`")); }
    Ok(execute_checkout(raw, gift_balance))
}

pub fn vip_discount_pct(subtotal: u64) -> u64 {
    assert!((subtotal <= 1000000000u64), "Axiom boundary precondition violated in `vip_discount_pct`: parameter `subtotal` violates refinement `self <= 1000000000`");
    if (subtotal >= 20000u64) {
        return 20u64;
    } else {
        if (subtotal >= 10000u64) {
            return 10u64;
        } else {
            return 5u64;
        }
    }
}

pub fn vip_discount_pct_checked(subtotal: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((subtotal <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `vip_discount_pct`: parameter `subtotal` violates refinement `self <= 1000000000`")); }
    Ok(vip_discount_pct(subtotal))
}

pub fn jurisdiction_tax_bps(region_code: String) -> Result<u64, String> {
    if (region_code.clone() == "US-CA".to_string()) {
        return Ok(825u64);
    } else {
        if (region_code.clone() == "US-NY".to_string()) {
            return Ok(888u64);
        } else {
            if (region_code.clone() == "US-OR".to_string()) {
                return Ok(0u64);
            } else {
                if (region_code.clone() == "EU-DE".to_string()) {
                    return Ok(1900u64);
                } else {
                    return Err("unsupported tax jurisdiction".to_string());
                }
            }
        }
    }
}

pub fn apply_discounts_ordered(subtotal: u64, pct: u64, coupon_cents: u64, coupon_first: bool) -> u64 {
    assert!((subtotal <= 1000000000u64), "Axiom boundary precondition violated in `apply_discounts_ordered`: parameter `subtotal` violates refinement `self <= 1000000000`");
    assert!((pct <= 100u64), "Axiom boundary precondition violated in `apply_discounts_ordered`: parameter `pct` violates refinement `self <= 100`");
    assert!((coupon_cents <= 1000000000u64), "Axiom boundary precondition violated in `apply_discounts_ordered`: parameter `coupon_cents` violates refinement `self <= 1000000000`");
    if coupon_first {
        let mut after_coupon: u64 = apply_fixed_coupon(subtotal, coupon_cents);
        return apply_pct_discount(after_coupon, pct);
    } else {
        return apply_stacked_discounts(subtotal, pct, coupon_cents);
    }
}

pub fn apply_discounts_ordered_checked(subtotal: u64, pct: u64, coupon_cents: u64, coupon_first: bool) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((subtotal <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_discounts_ordered`: parameter `subtotal` violates refinement `self <= 1000000000`")); }
    if !((pct <= 100u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_discounts_ordered`: parameter `pct` violates refinement `self <= 100`")); }
    if !((coupon_cents <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_discounts_ordered`: parameter `coupon_cents` violates refinement `self <= 1000000000`")); }
    Ok(apply_discounts_ordered(subtotal, pct, coupon_cents, coupon_first))
}

pub fn bogo_half_off_total(unit_cents: u64, qty: u64) -> u64 {
    assert!((unit_cents <= 1000000000u64), "Axiom boundary precondition violated in `bogo_half_off_total`: parameter `unit_cents` violates refinement `self <= 1000000000`");
    assert!(((qty >= 1u64) && (qty <= 10000u64)), "Axiom boundary precondition violated in `bogo_half_off_total`: parameter `qty` violates refinement `self >= 1 and self <= 10000`");
    assert!((axiom_rt::mul_u64(unit_cents, qty) <= 1000000000u64), "Axiom boundary precondition violated in `bogo_half_off_total`: requires `unit_cents * qty <= 1000000000`");
    let mut total: u64 = axiom_rt::mul_u64(unit_cents, qty);
    let mut discounted_items: u64 = axiom_rt::div_u64(qty, 2u64);
    let mut savings_per_item: u64 = axiom_rt::div_u64(unit_cents, 2u64);
    let mut savings: u64 = axiom_rt::mul_u64(discounted_items, savings_per_item);
    return axiom_rt::sub_u64(total, savings);
}

pub fn bogo_half_off_total_checked(unit_cents: u64, qty: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((unit_cents <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `bogo_half_off_total`: parameter `unit_cents` violates refinement `self <= 1000000000`")); }
    if !(((qty >= 1u64) && (qty <= 10000u64))) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `bogo_half_off_total`: parameter `qty` violates refinement `self >= 1 and self <= 10000`")); }
    if !((axiom_rt::mul_u64(unit_cents, qty) <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `bogo_half_off_total`: requires `unit_cents * qty <= 1000000000`")); }
    Ok(bogo_half_off_total(unit_cents, qty))
}

pub fn allocate_refund(refund_amount: u64, gift_used: u64, card_charge: u64) -> RefundSplit {
    assert!((refund_amount <= 2000000000u64), "Axiom boundary precondition violated in `allocate_refund`: parameter `refund_amount` violates refinement `self <= 2000000000`");
    assert!((gift_used <= 2000000000u64), "Axiom boundary precondition violated in `allocate_refund`: parameter `gift_used` violates refinement `self <= 2000000000`");
    assert!((card_charge <= 2000000000u64), "Axiom boundary precondition violated in `allocate_refund`: parameter `card_charge` violates refinement `self <= 2000000000`");
    assert!((axiom_rt::add_u64(gift_used, card_charge) <= 2000000000u64), "Axiom boundary precondition violated in `allocate_refund`: requires `gift_used + card_charge <= 2000000000`");
    assert!((refund_amount <= axiom_rt::add_u64(gift_used, card_charge)), "Axiom boundary precondition violated in `allocate_refund`: requires `refund_amount <= gift_used + card_charge`");
    if (refund_amount <= card_charge) {
        return RefundSplit { to_card: refund_amount, to_gift: 0u64 };
    } else {
        return RefundSplit { to_card: card_charge, to_gift: axiom_rt::sub_u64(refund_amount, card_charge) };
    }
}

pub fn allocate_refund_checked(refund_amount: u64, gift_used: u64, card_charge: u64) -> Result<RefundSplit, axiom_rt::BoundaryErr> {
    if !((refund_amount <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `allocate_refund`: parameter `refund_amount` violates refinement `self <= 2000000000`")); }
    if !((gift_used <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `allocate_refund`: parameter `gift_used` violates refinement `self <= 2000000000`")); }
    if !((card_charge <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `allocate_refund`: parameter `card_charge` violates refinement `self <= 2000000000`")); }
    if !((axiom_rt::add_u64(gift_used, card_charge) <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `allocate_refund`: requires `gift_used + card_charge <= 2000000000`")); }
    if !((refund_amount <= axiom_rt::add_u64(gift_used, card_charge))) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `allocate_refund`: requires `refund_amount <= gift_used + card_charge`")); }
    Ok(allocate_refund(refund_amount, gift_used, card_charge))
}

pub fn record_refund_tx(seen: std::collections::BTreeMap<String, u64>, refund_id: String, amount: u64) -> Result<std::collections::BTreeMap<String, u64>, String> {
    assert!((amount <= 2000000000u64), "Axiom boundary precondition violated in `record_refund_tx`: parameter `amount` violates refinement `self <= 2000000000`");
    if seen.clone().contains_key(&refund_id.clone()) {
        return Err("duplicate refund_id".to_string());
    }
    let mut updated: std::collections::BTreeMap<String, u64> = { let mut __m = seen.clone(); __m.insert(refund_id.clone(), amount); __m };
    return Ok(updated.clone());
}

pub fn record_refund_tx_checked(seen: std::collections::BTreeMap<String, u64>, refund_id: String, amount: u64) -> Result<Result<std::collections::BTreeMap<String, u64>, String>, axiom_rt::BoundaryErr> {
    if !((amount <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `record_refund_tx`: parameter `amount` violates refinement `self <= 2000000000`")); }
    Ok(record_refund_tx(seen, refund_id, amount))
}

pub fn validate_gift_card_expiry(expires_at_unix: i64, now_unix: i64) -> Result<bool, String> {
    if (expires_at_unix <= now_unix) {
        return Err("gift card expired".to_string());
    } else {
        return Ok(true);
    }
}

pub fn apply_store_credit(total: u64, credit_balance: u64) -> CreditSplit {
    assert!((total <= 2000000000u64), "Axiom boundary precondition violated in `apply_store_credit`: parameter `total` violates refinement `self <= 2000000000`");
    assert!((credit_balance <= 1000000000u64), "Axiom boundary precondition violated in `apply_store_credit`: parameter `credit_balance` violates refinement `self <= 1000000000`");
    if (total <= credit_balance) {
        return CreditSplit { credit_used: total, remaining_due: 0u64, credit_after: axiom_rt::sub_u64(credit_balance, total) };
    } else {
        return CreditSplit { credit_used: credit_balance, remaining_due: axiom_rt::sub_u64(total, credit_balance), credit_after: 0u64 };
    }
}

pub fn apply_store_credit_checked(total: u64, credit_balance: u64) -> Result<CreditSplit, axiom_rt::BoundaryErr> {
    if !((total <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_store_credit`: parameter `total` violates refinement `self <= 2000000000`")); }
    if !((credit_balance <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `apply_store_credit`: parameter `credit_balance` violates refinement `self <= 1000000000`")); }
    Ok(apply_store_credit(total, credit_balance))
}

pub fn bulk_discount_pct(qty: u64) -> u64 {
    assert!(((qty >= 1u64) && (qty <= 10000u64)), "Axiom boundary precondition violated in `bulk_discount_pct`: parameter `qty` violates refinement `self >= 1 and self <= 10000`");
    if (qty >= 100u64) {
        return 15u64;
    } else {
        if (qty >= 20u64) {
            return 10u64;
        } else {
            if (qty >= 5u64) {
                return 5u64;
            } else {
                return 0u64;
            }
        }
    }
}

pub fn bulk_discount_pct_checked(qty: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !(((qty >= 1u64) && (qty <= 10000u64))) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `bulk_discount_pct`: parameter `qty` violates refinement `self >= 1 and self <= 10000`")); }
    Ok(bulk_discount_pct(qty))
}

pub fn net_return_refund(item_paid: u64, is_defective: bool) -> ReturnCalc {
    assert!((item_paid <= 2000000000u64), "Axiom boundary precondition violated in `net_return_refund`: parameter `item_paid` violates refinement `self <= 2000000000`");
    if is_defective {
        return ReturnCalc { restock_fee: 0u64, refund_to_customer: item_paid };
    } else {
        let mut fee: u64 = axiom_rt::div_u64((axiom_rt::mul_u64(item_paid, 15u64)), 100u64);
        return ReturnCalc { restock_fee: fee, refund_to_customer: axiom_rt::sub_u64(item_paid, fee) };
    }
}

pub fn net_return_refund_checked(item_paid: u64, is_defective: bool) -> Result<ReturnCalc, axiom_rt::BoundaryErr> {
    if !((item_paid <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `net_return_refund`: parameter `item_paid` violates refinement `self <= 2000000000`")); }
    Ok(net_return_refund(item_paid, is_defective))
}

pub fn capped_checkout_discount(subtotal: u64, raw_discount: u64, max_discount_pct: u64) -> u64 {
    assert!((subtotal <= 1000000000u64), "Axiom boundary precondition violated in `capped_checkout_discount`: parameter `subtotal` violates refinement `self <= 1000000000`");
    assert!((raw_discount <= 1000000000u64), "Axiom boundary precondition violated in `capped_checkout_discount`: parameter `raw_discount` violates refinement `self <= 1000000000`");
    assert!((max_discount_pct <= 100u64), "Axiom boundary precondition violated in `capped_checkout_discount`: parameter `max_discount_pct` violates refinement `self <= 100`");
    let mut pct_cap: u64 = axiom_rt::div_u64((axiom_rt::mul_u64(subtotal, max_discount_pct)), 100u64);
    if (raw_discount <= pct_cap) {
        return raw_discount;
    } else {
        return pct_cap;
    }
}

pub fn capped_checkout_discount_checked(subtotal: u64, raw_discount: u64, max_discount_pct: u64) -> Result<u64, axiom_rt::BoundaryErr> {
    if !((subtotal <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `capped_checkout_discount`: parameter `subtotal` violates refinement `self <= 1000000000`")); }
    if !((raw_discount <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `capped_checkout_discount`: parameter `raw_discount` violates refinement `self <= 1000000000`")); }
    if !((max_discount_pct <= 100u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `capped_checkout_discount`: parameter `max_discount_pct` violates refinement `self <= 100`")); }
    Ok(capped_checkout_discount(subtotal, raw_discount, max_discount_pct))
}

pub fn redeem_coupon_once(used: std::collections::BTreeMap<String, u64>, code: String, order_id: u64) -> Result<std::collections::BTreeMap<String, u64>, String> {
    if used.clone().contains_key(&code.clone()) {
        return Err("coupon already redeemed".to_string());
    }
    let mut updated: std::collections::BTreeMap<String, u64> = { let mut __m = used.clone(); __m.insert(code.clone(), order_id); __m };
    return Ok(updated.clone());
}

pub fn split_payment_three_way(total: u64, credit_balance: u64, gift_balance: u64) -> ThreeWaySplit {
    assert!((total <= 2000000000u64), "Axiom boundary precondition violated in `split_payment_three_way`: parameter `total` violates refinement `self <= 2000000000`");
    assert!((credit_balance <= 1000000000u64), "Axiom boundary precondition violated in `split_payment_three_way`: parameter `credit_balance` violates refinement `self <= 1000000000`");
    assert!((gift_balance <= 1000000000u64), "Axiom boundary precondition violated in `split_payment_three_way`: parameter `gift_balance` violates refinement `self <= 1000000000`");
    let mut credit_split: CreditSplit = apply_store_credit(total, credit_balance);
    let mut gift_split: PaymentSplit = apply_gift_card(credit_split.clone().remaining_due, gift_balance);
    return ThreeWaySplit { credit_used: credit_split.clone().credit_used, gift_used: gift_split.clone().gift_used, card_charge: gift_split.clone().card_charge, credit_after: credit_split.clone().credit_after, gift_after: gift_split.clone().gift_remaining };
}

pub fn split_payment_three_way_checked(total: u64, credit_balance: u64, gift_balance: u64) -> Result<ThreeWaySplit, axiom_rt::BoundaryErr> {
    if !((total <= 2000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `split_payment_three_way`: parameter `total` violates refinement `self <= 2000000000`")); }
    if !((credit_balance <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `split_payment_three_way`: parameter `credit_balance` violates refinement `self <= 1000000000`")); }
    if !((gift_balance <= 1000000000u64)) { return Err(axiom_rt::BoundaryErr::new("Axiom boundary precondition violated in `split_payment_three_way`: parameter `gift_balance` violates refinement `self <= 1000000000`")); }
    Ok(split_payment_three_way(total, credit_balance, gift_balance))
}

