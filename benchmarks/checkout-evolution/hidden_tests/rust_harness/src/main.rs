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

    // Tickets 13-18 (20 hidden adversarial cases)
    check("T13_ca", jurisdiction_tax_bps("US-CA") == Ok(825));
    check("T13_ny", jurisdiction_tax_bps("US-NY") == Ok(888));
    check("T13_or_zero", jurisdiction_tax_bps("US-OR") == Ok(0));
    check("T13_de", jurisdiction_tax_bps("EU-DE") == Ok(1900));
    check("T13_unknown_err", jurisdiction_tax_bps("XX-ZZ").is_err());
    check("T14_pct_first", apply_discounts_ordered(10000, 20, 1000, false) == 7000);
    check("T14_coupon_first", apply_discounts_ordered(10000, 20, 1000, true) == 7200);
    check("T14_coupon_first_clamps_zero", apply_discounts_ordered(1000, 50, 2000, true) == 0);
    check("T15_bogo_single_item", bogo_half_off_total(1000, 1) == 1000);
    check("T15_bogo_two_items", bogo_half_off_total(1000, 2) == 1500);
    check("T15_bogo_three_items_odd_cents", bogo_half_off_total(999, 3) == 2498);
    check("T15_bogo_four_items", bogo_half_off_total(2000, 4) == 6000);
    let r1 = allocate_refund(1500, 2000, 3000);
    check("T16_all_to_card", r1.to_card == 1500 && r1.to_gift == 0);
    let r2 = allocate_refund(4000, 2000, 3000);
    check("T16_split_card_and_gift", r2.to_card == 3000 && r2.to_gift == 1000);
    let r3 = allocate_refund(5000, 2000, 3000);
    check("T16_full_refund", r3.to_card == 3000 && r3.to_gift == 2000);
    let r4 = allocate_refund(1000, 2000, 0);
    check("T16_zero_card_all_gift", r4.to_card == 0 && r4.to_gift == 1000);
    let seen = std::collections::BTreeMap::new();
    let tx1 = record_refund_tx(&seen, "ref_1", 500);
    let tx2 = tx1.as_ref().ok().map(|m| record_refund_tx(m, "ref_1", 500));
    check("T17_idempotent_new_and_dup", tx1.is_ok() && matches!(tx2, Some(Err(_))));
    check("T18_valid_future", validate_gift_card_expiry(2000000000, 1700000000) == Ok(true));
    check("T18_exact_boundary_expired", validate_gift_card_expiry(1700000000, 1700000000).is_err());
    check("T18_past_expired", validate_gift_card_expiry(1600000000, 1700000000).is_err());

    // Tickets 19-24 (16 hidden adversarial cases)
    let c1 = apply_store_credit(5000, 1800);
    check("T19_partial_credit", c1.credit_used == 1800 && c1.remaining_due == 3200 && c1.credit_after == 0);
    let c2 = apply_store_credit(1200, 3000);
    check("T19_surplus_credit", c2.credit_used == 1200 && c2.remaining_due == 0 && c2.credit_after == 1800);
    let c3 = apply_store_credit(0, 500);
    check("T19_zero_total", c3.credit_used == 0 && c3.remaining_due == 0 && c3.credit_after == 500);
    check("T20_bulk_tiers", [1, 4, 5, 19, 20, 99, 100, 500].map(bulk_discount_pct) == [0, 0, 5, 5, 10, 10, 15, 15]);
    let nr1 = net_return_refund(4999, true);
    check("T21_defective_no_fee", nr1.restock_fee == 0 && nr1.refund_to_customer == 4999);
    let nr2 = net_return_refund(999, false);
    check("T21_non_defective_floor", nr2.restock_fee == 149 && nr2.refund_to_customer == 850);
    let nr3 = net_return_refund(10000, false);
    check("T21_non_defective_exact", nr3.restock_fee == 1500 && nr3.refund_to_customer == 8500);
    check("T22_capped_by_pct", capped_checkout_discount(10000, 4000, 25) == 2500);
    check("T22_below_pct_cap", capped_checkout_discount(10000, 1200, 25) == 1200);
    check("T22_zero_pct_cap", capped_checkout_discount(10000, 1200, 0) == 0);
    check("T22_odd_floor", capped_checkout_discount(999, 500, 15) == 149);
    let mut used = std::collections::BTreeMap::new();
    used.insert("OLD_COUPON".to_string(), 99);
    let cp1 = redeem_coupon_once(&used, "SAVE10", 42);
    let cp2 = cp1.as_ref().ok().map(|m| redeem_coupon_once(m, "SAVE10", 42));
    check(
        "T23_coupon_frame_and_dup",
        cp1.as_ref().ok().and_then(|m| m.get("OLD_COUPON").copied()) == Some(99)
            && cp1.as_ref().ok().and_then(|m| m.get("SAVE10").copied()) == Some(42)
            && matches!(cp2, Some(Err(_))),
    );
    let s1 = split_payment_three_way(10000, 2000, 3000);
    check("T24_all_three_used", s1.credit_used == 2000 && s1.gift_used == 3000 && s1.card_charge == 5000 && s1.credit_after == 0 && s1.gift_after == 0);
    let s2 = split_payment_three_way(1500, 4000, 3000);
    check("T24_credit_covers_all", s2.credit_used == 1500 && s2.gift_used == 0 && s2.card_charge == 0 && s2.credit_after == 2500 && s2.gift_after == 3000);
    let s3 = split_payment_three_way(4500, 2000, 5000);
    check("T24_credit_and_gift_cover_all", s3.credit_used == 2000 && s3.gift_used == 2500 && s3.card_charge == 0 && s3.credit_after == 0 && s3.gift_after == 2500);
    let s4 = split_payment_three_way(4500, 0, 0);
    check("T24_zero_balances", s4.credit_used == 0 && s4.gift_used == 0 && s4.card_charge == 4500 && s4.credit_after == 0 && s4.gift_after == 0);
    (pass, fail)
}

fn run_axiom_suite() -> (usize, Vec<String>) {
    use checkout_v24::*;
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
        let bytes = raw.as_bytes().to_vec();
        check(id, CheckoutRequest_parse_json(bytes.clone()).is_ok() == *expect_ok);
        assert_eq!(execute_checkout(bytes, 0).is_ok(), *expect_ok, "checkout for {id}");
    }

    // Tickets 13-18 (20 hidden adversarial cases)
    check("T13_ca", jurisdiction_tax_bps("US-CA".to_string()) == Ok(825));
    check("T13_ny", jurisdiction_tax_bps("US-NY".to_string()) == Ok(888));
    check("T13_or_zero", jurisdiction_tax_bps("US-OR".to_string()) == Ok(0));
    check("T13_de", jurisdiction_tax_bps("EU-DE".to_string()) == Ok(1900));
    check("T13_unknown_err", jurisdiction_tax_bps("XX-ZZ".to_string()).is_err());
    check("T14_pct_first", apply_discounts_ordered(10000, 20, 1000, false) == 7000);
    check("T14_coupon_first", apply_discounts_ordered(10000, 20, 1000, true) == 7200);
    check("T14_coupon_first_clamps_zero", apply_discounts_ordered(1000, 50, 2000, true) == 0);
    check("T15_bogo_single_item", bogo_half_off_total(1000, 1) == 1000);
    check("T15_bogo_two_items", bogo_half_off_total(1000, 2) == 1500);
    check("T15_bogo_three_items_odd_cents", bogo_half_off_total(999, 3) == 2498);
    check("T15_bogo_four_items", bogo_half_off_total(2000, 4) == 6000);
    let r1 = allocate_refund(1500, 2000, 3000);
    check("T16_all_to_card", r1.to_card == 1500 && r1.to_gift == 0);
    let r2 = allocate_refund(4000, 2000, 3000);
    check("T16_split_card_and_gift", r2.to_card == 3000 && r2.to_gift == 1000);
    let r3 = allocate_refund(5000, 2000, 3000);
    check("T16_full_refund", r3.to_card == 3000 && r3.to_gift == 2000);
    let r4 = allocate_refund(1000, 2000, 0);
    check("T16_zero_card_all_gift", r4.to_card == 0 && r4.to_gift == 1000);
    let seen = std::collections::BTreeMap::new();
    let tx1 = record_refund_tx(seen, "ref_1".to_string(), 500);
    let tx2 = tx1.as_ref().ok().map(|m| record_refund_tx(m.clone(), "ref_1".to_string(), 500));
    check("T17_idempotent_new_and_dup", tx1.is_ok() && matches!(tx2, Some(Err(_))));
    check("T18_valid_future", validate_gift_card_expiry(2000000000, 1700000000) == Ok(true));
    check("T18_exact_boundary_expired", validate_gift_card_expiry(1700000000, 1700000000).is_err());
    check("T18_past_expired", validate_gift_card_expiry(1600000000, 1700000000).is_err());

    // Tickets 19-24 (16 hidden adversarial cases)
    let c1 = apply_store_credit(5000, 1800);
    check("T19_partial_credit", c1.credit_used == 1800 && c1.remaining_due == 3200 && c1.credit_after == 0);
    let c2 = apply_store_credit(1200, 3000);
    check("T19_surplus_credit", c2.credit_used == 1200 && c2.remaining_due == 0 && c2.credit_after == 1800);
    let c3 = apply_store_credit(0, 500);
    check("T19_zero_total", c3.credit_used == 0 && c3.remaining_due == 0 && c3.credit_after == 500);
    check("T20_bulk_tiers", [1, 4, 5, 19, 20, 99, 100, 500].map(bulk_discount_pct) == [0, 0, 5, 5, 10, 10, 15, 15]);
    let nr1 = net_return_refund(4999, true);
    check("T21_defective_no_fee", nr1.restock_fee == 0 && nr1.refund_to_customer == 4999);
    let nr2 = net_return_refund(999, false);
    check("T21_non_defective_floor", nr2.restock_fee == 149 && nr2.refund_to_customer == 850);
    let nr3 = net_return_refund(10000, false);
    check("T21_non_defective_exact", nr3.restock_fee == 1500 && nr3.refund_to_customer == 8500);
    check("T22_capped_by_pct", capped_checkout_discount(10000, 4000, 25) == 2500);
    check("T22_below_pct_cap", capped_checkout_discount(10000, 1200, 25) == 1200);
    check("T22_zero_pct_cap", capped_checkout_discount(10000, 1200, 0) == 0);
    check("T22_odd_floor", capped_checkout_discount(999, 500, 15) == 149);
    let mut used = std::collections::BTreeMap::new();
    used.insert("OLD_COUPON".to_string(), 99);
    let cp1 = redeem_coupon_once(used, "SAVE10".to_string(), 42);
    let cp2 = cp1.as_ref().ok().map(|m| redeem_coupon_once(m.clone(), "SAVE10".to_string(), 42));
    check(
        "T23_coupon_frame_and_dup",
        cp1.as_ref().ok().and_then(|m| m.get("OLD_COUPON").copied()) == Some(99)
            && cp1.as_ref().ok().and_then(|m| m.get("SAVE10").copied()) == Some(42)
            && matches!(cp2, Some(Err(_))),
    );
    let s1 = split_payment_three_way(10000, 2000, 3000);
    check("T24_all_three_used", s1.credit_used == 2000 && s1.gift_used == 3000 && s1.card_charge == 5000 && s1.credit_after == 0 && s1.gift_after == 0);
    let s2 = split_payment_three_way(1500, 4000, 3000);
    check("T24_credit_covers_all", s2.credit_used == 1500 && s2.gift_used == 0 && s2.card_charge == 0 && s2.credit_after == 2500 && s2.gift_after == 3000);
    let s3 = split_payment_three_way(4500, 2000, 5000);
    check("T24_credit_and_gift_cover_all", s3.credit_used == 2000 && s3.gift_used == 2500 && s3.card_charge == 0 && s3.credit_after == 0 && s3.gift_after == 2500);
    let s4 = split_payment_three_way(4500, 0, 0);
    check("T24_zero_balances", s4.credit_used == 0 && s4.gift_used == 0 && s4.card_charge == 4500 && s4.credit_after == 0 && s4.gift_after == 0);
    (pass, fail)
}

fn main() {
    let (r_pass, r_fail) = run_rust_suite();
    let (a_pass, a_fail) = run_axiom_suite();
    println!("Rust  hidden adversarial suite: {r_pass}/72 passed, {} failed {:?}", r_fail.len(), r_fail);
    println!("Axiom hidden adversarial suite: {a_pass}/72 passed, {} failed {:?}", a_fail.len(), a_fail);
    assert!(r_fail.is_empty(), "Rust failures: {r_fail:?}");
    assert!(a_fail.is_empty(), "Axiom failures: {a_fail:?}");
    assert_eq!((r_pass, a_pass), (72, 72));
}
