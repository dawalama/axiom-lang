use checkout_v24::{
    apply_gift_card_checked, apply_pct_discount_checked, checkout_quote_checked, earn_points,
    line_total_checked, process_refund, redeem_points_checked, vip_discount_pct,
    CheckoutRequest_parse_json,
};

fn fmt_usd(cents: u64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

fn main() {
    println!("=== Axiom Verified Checkout App (Rust Host + Axiom rust-lib Core) ===\n");

    // 1. Parse untrusted JSON through Axiom's @boundary(json) trust edge.
    let valid_json = br#"{"sku":"HOODIE-NVY-L","unit_cents":4500,"qty":2,"pct":15,"coupon_cents":500,"tax_bps":825,"is_express":false}"#;
    let req = CheckoutRequest_parse_json(valid_json.to_vec()).expect("valid checkout JSON");

    // 2. Compute verified subtotal, VIP tier, quote, gift card split, and loyalty points.
    let subtotal = line_total_checked(req.unit_cents, req.qty).expect("line_total within bounds");
    let vip_pct = vip_discount_pct(subtotal);
    let effective_pct = req.pct.max(vip_pct);
    let quote = checkout_quote_checked(
        subtotal,
        effective_pct,
        req.coupon_cents,
        req.tax_bps,
        req.is_express,
    )
    .expect("verified quote");

    let payment = apply_gift_card_checked(quote.total, 2500).expect("verified gift split");
    let points_earned = earn_points(payment.card_charge);
    let max_loyalty_discount =
        redeem_points_checked(quote.total, 10_000).expect("verified loyalty cap");

    println!("Order SKU:       {} (qty {})", req.sku, req.qty);
    println!("Subtotal:        {}", fmt_usd(subtotal));
    println!(
        "Discount:        {}% + {} coupon -> {}",
        effective_pct,
        fmt_usd(req.coupon_cents),
        fmt_usd(quote.discounted)
    );
    println!("Shipping:        {}", fmt_usd(quote.shipping));
    println!("Tax ({} bps):   {}", req.tax_bps, fmt_usd(quote.tax));
    println!("Total:           {}", fmt_usd(quote.total));
    println!(
        "Payment Split:   Gift Card {} | Card Charge {} | Gift Remaining {}",
        fmt_usd(payment.gift_used),
        fmt_usd(payment.card_charge),
        fmt_usd(payment.gift_remaining)
    );
    println!(
        "Loyalty:         Earned {} pts | Max redeemable on this order: {}",
        points_earned,
        fmt_usd(max_loyalty_discount)
    );

    // 3. Partial refund verification.
    let refund = process_refund(quote.total, 0, 1500).expect("valid partial refund");
    println!(
        "Partial Refund:  Refunded {} | Remaining refundable {}",
        fmt_usd(refund.new_refunded),
        fmt_usd(refund.remaining_refundable)
    );
    let over_refund = process_refund(quote.total, refund.new_refunded, quote.total);
    println!(
        "Over-refund:     {} (rejected by verified core)",
        over_refund.unwrap_err()
    );

    // 4. Host trust boundary protection: bad JSON & invalid host calls are blocked.
    let bad_json = br#"{"sku":"","unit_cents":4500,"qty":2,"pct":150,"coupon_cents":0,"tax_bps":825,"is_express":false}"#;
    let bad_parse = CheckoutRequest_parse_json(bad_json.to_vec());
    println!(
        "Bad JSON check:  {} (rejected at @boundary(json))",
        bad_parse.unwrap_err()
    );

    let bad_host_call = apply_pct_discount_checked(5000, 150);
    println!(
        "Bad host call:   {} (rejected at rust-lib boundary)",
        bad_host_call.unwrap_err().message
    );
}
