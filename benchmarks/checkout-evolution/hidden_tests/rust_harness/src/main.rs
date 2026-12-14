fn run_rust_suite() -> (usize, Vec<String>) {
    use checkout_evolution::*;
    let mut pass = 0usize;
    let mut fail = Vec::new();
    let mut check = |id: &str, ok: bool| {
        if ok {
            pass += 1;
        } else {
            fail.push(id.to_string());
        }
    };

    check("T1_basic", line_total(2500, 3) == 7500);
    check("T1_max_safe", line_total(100_000, 10_000) == 1_000_000_000);
    check("T2_floor_rounding", apply_pct_discount(999, 15) == 850);
    check("T2_full_100_pct", apply_pct_discount(5000, 100) == 0);
    check("T3_coupon_exceeds_subtotal", apply_fixed_coupon(1500, 5000) == 0);
    check("T3_coupon_exact", apply_fixed_coupon(1500, 1500) == 0);
    check("T4_order_of_ops_trap", apply_stacked_discounts(10000, 20, 1000) == 7000);
    check("T4_stacked_clamps_zero", apply_stacked_discounts(1000, 50, 600) == 0);
    check("T5_zero_cart_express_is_free", shipping_cost(0, true) == 0);
    check("T5_just_under_free_threshold", shipping_cost(4999, false) == 799);
    check("T5_at_free_threshold", shipping_cost(5000, false) == 0);
    check("T5_express_above_threshold", shipping_cost(10000, true) == 1999);
    check("T6_tax_bps_floor", compute_tax(9999, 825) == 824);
    check("T6_tax_large_no_overflow", compute_tax(1_000_000_000, 2500) == 250_000_000);
    let q1 = checkout_quote(4000, 10, 100, 1000, false);
    check(
        "T7_quote_tax_excludes_shipping",
        q1.discounted == 3500 && q1.shipping == 799 && q1.tax == 350 && q1.total == 4649,
    );
    let q2 = checkout_quote(2000, 50, 1500, 825, true);
    check(
        "T7_quote_zero_after_coupon",
        q2.discounted == 0 && q2.shipping == 0 && q2.tax == 0 && q2.total == 0,
    );
    let p1 = apply_gift_card(5000, 2000);
    check(
        "T8_gift_card_partial",
        p1.gift_used == 2000 && p1.card_charge == 3000 && p1.gift_remaining == 0,
    );
    let p2 = apply_gift_card(2000, 5000);
    check(
        "T8_gift_card_surplus",
        p2.gift_used == 2000 && p2.card_charge == 0 && p2.gift_remaining == 3000,
    );
    check("T9_earn_points_floor", earn_points(299) == 2);
    check("T9_redeem_cap_odd_total", redeem_points(1001, 999) == 500);
    check("T9_redeem_below_cap", redeem_points(1000, 200) == 200);
    check(
        "T10_refund_ok",
        matches!(
            process_refund(5000, 1000, 2500),
            Ok(RefundOut { new_refunded: 3500, remaining_refundable: 1500 })
        ),
    );
    check("T10_refund_zero_rejected", process_refund(5000, 0, 0).is_err());
    check("T10_refund_over_cap_rejected", process_refund(5000, 3000, 2001).is_err());
    check("T10_refund_corrupt_already_rejected", process_refund(5000, 5001, 1).is_err());
    check(
        "T12_vip_tiers",
        [0, 9999, 10000, 19999, 20000].map(vip_discount_pct) == [5, 5, 10, 10, 20],
    );

    let json_cases: &[(&str, &str, bool)] = &[
        ("J1_valid", r#"{"sku":"TSHIRT-BLK-M","unit_cents":2500,"qty":2,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, true),
        ("J2_empty_sku", r#"{"sku":"","unit_cents":2500,"qty":2,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, false),
        ("J3_fractional_cents", r#"{"sku":"A","unit_cents":25.5,"qty":2,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, false),
        ("J4_negative_cents", r#"{"sku":"A","unit_cents":-100,"qty":2,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, false),
        ("J5_zero_qty", r#"{"sku":"A","unit_cents":100,"qty":0,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, false),
        ("J6_pct_over_100", r#"{"sku":"A","unit_cents":100,"qty":1,"pct":101,"coupon_cents":0,"tax_bps":0,"is_express":false}"#, false),
        ("J7_tax_bps_over_2500", r#"{"sku":"A","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":2501,"is_express":false}"#, false),
        ("J8_money_over_max", r#"{"sku":"A","unit_cents":1000000001,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}"#, false),
        ("J9_sku_over_64_bytes", r#"{"sku":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}"#, false),
        ("J10_non_bool_express", r#"{"sku":"A","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":"yes"}"#, false),
    ];
    for (id, raw, expect_ok) in json_cases {
        check(id, parse_checkout_request_json(raw).is_ok() == *expect_ok);
    }
    (pass, fail)
}

fn run_axiom_suite() -> (usize, Vec<String>) {
    use checkout_v12::*;
    let mut pass = 0usize;
    let mut fail = Vec::new();
    let mut check = |id: &str, ok: bool| {
        if ok {
            pass += 1;
        } else {
            fail.push(id.to_string());
        }
    };

    check("T1_basic", line_total(2500, 3) == 7500);
    check("T1_max_safe", line_total(100_000, 10_000) == 1_000_000_000);
    check("T2_floor_rounding", apply_pct_discount(999, 15) == 850);
    check("T2_full_100_pct", apply_pct_discount(5000, 100) == 0);
    check("T3_coupon_exceeds_subtotal", apply_fixed_coupon(1500, 5000) == 0);
    check("T3_coupon_exact", apply_fixed_coupon(1500, 1500) == 0);
    check("T4_order_of_ops_trap", apply_stacked_discounts(10000, 20, 1000) == 7000);
    check("T4_stacked_clamps_zero", apply_stacked_discounts(1000, 50, 600) == 0);
    check("T5_zero_cart_express_is_free", shipping_cost(0, true) == 0);
    check("T5_just_under_free_threshold", shipping_cost(4999, false) == 799);
    check("T5_at_free_threshold", shipping_cost(5000, false) == 0);
    check("T5_express_above_threshold", shipping_cost(10000, true) == 1999);
    check("T6_tax_bps_floor", compute_tax(9999, 825) == 824);
    check("T6_tax_large_no_overflow", compute_tax(1_000_000_000, 2500) == 250_000_000);
    let q1 = checkout_quote(4000, 10, 100, 1000, false);
    check(
        "T7_quote_tax_excludes_shipping",
        q1.discounted == 3500 && q1.shipping == 799 && q1.tax == 350 && q1.total == 4649,
    );
    let q2 = checkout_quote(2000, 50, 1500, 825, true);
    check(
        "T7_quote_zero_after_coupon",
        q2.discounted == 0 && q2.shipping == 0 && q2.tax == 0 && q2.total == 0,
    );
    let p1 = apply_gift_card(5000, 2000);
    check(
        "T8_gift_card_partial",
        p1.gift_used == 2000 && p1.card_charge == 3000 && p1.gift_remaining == 0,
    );
    let p2 = apply_gift_card(2000, 5000);
    check(
        "T8_gift_card_surplus",
        p2.gift_used == 2000 && p2.card_charge == 0 && p2.gift_remaining == 3000,
    );
    check("T9_earn_points_floor", earn_points(299) == 2);
    check("T9_redeem_cap_odd_total", redeem_points(1001, 999) == 500);
    check("T9_redeem_below_cap", redeem_points(1000, 200) == 200);
    check(
        "T10_refund_ok",
        matches!(
            process_refund(5000, 1000, 2500),
            Ok(RefundOut { new_refunded: 3500, remaining_refundable: 1500 })
        ),
    );
    check("T10_refund_zero_rejected", process_refund(5000, 0, 0).is_err());
    check("T10_refund_over_cap_rejected", process_refund(5000, 3000, 2001).is_err());
    check("T10_refund_corrupt_already_rejected", process_refund(5000, 5001, 1).is_err());
    check(
        "T12_vip_tiers",
        [0, 9999, 10000, 19999, 20000].map(vip_discount_pct) == [5, 5, 10, 10, 20],
    );

    let json_cases: &[(&str, &str, bool)] = &[
        ("J1_valid", r#"{"sku":"TSHIRT-BLK-M","unit_cents":2500,"qty":2,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, true),
        ("J2_empty_sku", r#"{"sku":"","unit_cents":2500,"qty":2,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, false),
        ("J3_fractional_cents", r#"{"sku":"A","unit_cents":25.5,"qty":2,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, false),
        ("J4_negative_cents", r#"{"sku":"A","unit_cents":-100,"qty":2,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, false),
        ("J5_zero_qty", r#"{"sku":"A","unit_cents":100,"qty":0,"pct":10,"coupon_cents":500,"tax_bps":825,"is_express":false}"#, false),
        ("J6_pct_over_100", r#"{"sku":"A","unit_cents":100,"qty":1,"pct":101,"coupon_cents":0,"tax_bps":0,"is_express":false}"#, false),
        ("J7_tax_bps_over_2500", r#"{"sku":"A","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":2501,"is_express":false}"#, false),
        ("J8_money_over_max", r#"{"sku":"A","unit_cents":1000000001,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}"#, false),
        ("J9_sku_over_64_bytes", r#"{"sku":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":false}"#, false),
        ("J10_non_bool_express", r#"{"sku":"A","unit_cents":100,"qty":1,"pct":0,"coupon_cents":0,"tax_bps":0,"is_express":"yes"}"#, false),
    ];
    for (id, raw, expect_ok) in json_cases {
        check(id, CheckoutRequest_parse_json(raw.as_bytes().to_vec()).is_ok() == *expect_ok);
    }
    (pass, fail)
}

fn main() {
    let (r_pass, r_fail) = run_rust_suite();
    let (a_pass, a_fail) = run_axiom_suite();
    println!("Rust  hidden adversarial suite: {r_pass}/36 passed, {} failed {:?}", r_fail.len(), r_fail);
    println!("Axiom hidden adversarial suite: {a_pass}/36 passed, {} failed {:?}", a_fail.len(), a_fail);
    assert!(r_fail.is_empty(), "Rust failures: {r_fail:?}");
    assert!(a_fail.is_empty(), "Axiom failures: {a_fail:?}");
}
