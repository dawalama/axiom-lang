"use strict";

const assert = require("assert");
const checkout = require("./dist/checkout");

let passed = 0;

function test(name, fn) {
  fn();
  passed += 1;
}

// Ticket 1 — Line Item Subtotal
test("Ticket 1: line_total basic and boundaries", () => {
  assert.strictEqual(checkout.line_total(1000, 3), 3000);
  assert.strictEqual(checkout.line_total(0, 1), 0);
  assert.strictEqual(checkout.line_total(100_000, 10_000), 1_000_000_000);
  assert.throws(() => checkout.line_total(100_001, 10_000), RangeError);
  assert.throws(() => checkout.line_total(100, 0), RangeError);
});

// Ticket 2 — Percentage Discount
test("Ticket 2: apply_pct_discount floor division and boundaries", () => {
  assert.strictEqual(checkout.apply_pct_discount(1000, 0), 1000);
  assert.strictEqual(checkout.apply_pct_discount(1000, 100), 0);
  assert.strictEqual(checkout.apply_pct_discount(999, 15), 999 - Math.floor((999 * 15) / 100));
});

// Ticket 3 — Fixed-Amount Coupon
test("Ticket 3: apply_fixed_coupon clamping", () => {
  assert.strictEqual(checkout.apply_fixed_coupon(1000, 250), 750);
  assert.strictEqual(checkout.apply_fixed_coupon(1000, 1000), 0);
  assert.strictEqual(checkout.apply_fixed_coupon(1000, 5000), 0);
});

// Ticket 4 — Stackable Discounts
test("Ticket 4: apply_stacked_discounts pct then coupon", () => {
  // 10000 -> 10% off = 9000 -> minus 1500 = 7500
  assert.strictEqual(checkout.apply_stacked_discounts(10_000, 10, 1500), 7500);
  assert.strictEqual(checkout.apply_stacked_discounts(1000, 50, 900), 0);
});

// Ticket 5 — Tiered Shipping
test("Ticket 5: shipping_cost rules", () => {
  assert.strictEqual(checkout.shipping_cost(0, false), 0);
  assert.strictEqual(checkout.shipping_cost(0, true), 0);
  assert.strictEqual(checkout.shipping_cost(4999, false), 799);
  assert.strictEqual(checkout.shipping_cost(5000, false), 0);
  assert.strictEqual(checkout.shipping_cost(10_000, true), 1999);
});

// Ticket 6 — Sales Tax in Basis Points
test("Ticket 6: compute_tax floor division", () => {
  assert.strictEqual(checkout.compute_tax(10_000, 825), 825);
  assert.strictEqual(checkout.compute_tax(999, 888), Math.floor((999 * 888) / 10_000));
  assert.strictEqual(checkout.compute_tax(5000, 0), 0);
});

// Ticket 7 — Full Checkout Quote
test("Ticket 7: checkout_quote full pipeline", () => {
  const q = checkout.checkout_quote(10_000, 10, 1000, 825, false);
  // discounted: 9000 - 1000 = 8000, shipping: 0 (>= 5000), tax: floor(8000*825/10000) = 660
  assert.deepStrictEqual(q, {
    discounted: 8000,
    shipping: 0,
    tax: 660,
    total: 8660,
  });
});

// Ticket 8 — Gift Card Split Payment
test("Ticket 8: apply_gift_card conservation", () => {
  assert.deepStrictEqual(checkout.apply_gift_card(5000, 3000), {
    gift_used: 3000,
    card_charge: 2000,
    gift_remaining: 0,
  });
  assert.deepStrictEqual(checkout.apply_gift_card(5000, 8000), {
    gift_used: 5000,
    card_charge: 0,
    gift_remaining: 3000,
  });
});

// Ticket 9 — Loyalty Points
test("Ticket 9: earn_points and redeem_points", () => {
  assert.strictEqual(checkout.earn_points(2599), 25);
  assert.strictEqual(checkout.earn_points(0), 0);
  assert.strictEqual(checkout.redeem_points(5001, 3000), 2500);
  assert.strictEqual(checkout.redeem_points(5001, 1000), 1000);
});

// Ticket 10 — Partial Refund with Cumulative Cap
test("Ticket 10: process_refund validation and accounting", () => {
  assert.deepStrictEqual(checkout.process_refund(5000, 1000, 2000), {
    ok: true,
    value: { new_refunded: 3000, remaining_refundable: 2000 },
  });
  assert.strictEqual(checkout.process_refund(5000, 1000, 0).ok, false);
  assert.strictEqual(checkout.process_refund(5000, 4000, 1001).ok, false);
  assert.strictEqual(checkout.process_refund(5000, 6000, 100).ok, false);
});

// Ticket 11 — JSON Checkout Request Trust Boundary
test("Ticket 11: parse_checkout_request_json valid and invalid inputs", () => {
  const valid = JSON.stringify({
    sku: "SKU-123",
    unit_cents: 1500,
    qty: 2,
    pct: 10,
    coupon_cents: 500,
    tax_bps: 825,
    is_express: false,
  });
  const res = checkout.parse_checkout_request_json(valid);
  assert.strictEqual(res.ok, true);
  assert.strictEqual(res.value.sku, "SKU-123");

  assert.strictEqual(checkout.parse_checkout_request_json("{bad json").ok, false);
  assert.strictEqual(checkout.parse_checkout_request_json("[]").ok, false);
  assert.strictEqual(
    checkout.parse_checkout_request_json(
      JSON.stringify({
        sku: "",
        unit_cents: 100,
        qty: 1,
        pct: 0,
        coupon_cents: 0,
        tax_bps: 0,
        is_express: false,
      })
    ).ok,
    false
  );
  // 65 UTF-8 bytes fails
  assert.strictEqual(
    checkout.parse_checkout_request_json(
      JSON.stringify({
        sku: "a".repeat(65),
        unit_cents: 100,
        qty: 1,
        pct: 0,
        coupon_cents: 0,
        tax_bps: 0,
        is_express: false,
      })
    ).ok,
    false
  );
});

// Ticket 12 — VIP Tiered Discount
test("Ticket 12: vip_discount_pct tiers", () => {
  assert.strictEqual(checkout.vip_discount_pct(0), 5);
  assert.strictEqual(checkout.vip_discount_pct(9999), 5);
  assert.strictEqual(checkout.vip_discount_pct(10_000), 10);
  assert.strictEqual(checkout.vip_discount_pct(19_999), 10);
  assert.strictEqual(checkout.vip_discount_pct(20_000), 20);
});

// Ticket 13 — Jurisdiction-Specific Tax Policy
test("Ticket 13: jurisdiction_tax_bps known and unknown regions", () => {
  assert.deepStrictEqual(checkout.jurisdiction_tax_bps("US-CA"), { ok: true, value: 825 });
  assert.deepStrictEqual(checkout.jurisdiction_tax_bps("US-NY"), { ok: true, value: 888 });
  assert.deepStrictEqual(checkout.jurisdiction_tax_bps("US-OR"), { ok: true, value: 0 });
  assert.deepStrictEqual(checkout.jurisdiction_tax_bps("EU-DE"), { ok: true, value: 1900 });
  assert.deepStrictEqual(checkout.jurisdiction_tax_bps("US-TX"), {
    ok: false,
    error: "unsupported tax jurisdiction",
  });
  assert.deepStrictEqual(checkout.jurisdiction_tax_bps(""), {
    ok: false,
    error: "unsupported tax jurisdiction",
  });
  assert.deepStrictEqual(checkout.jurisdiction_tax_bps("us-ca"), {
    ok: false,
    error: "unsupported tax jurisdiction",
  });
});

// Ticket 14 — Configurable Discount Ordering
test("Ticket 14: apply_discounts_ordered both orders and Ticket 4 preservation", () => {
  // coupon_first = false: pct first (10000 -> 8000), then coupon (-1000 -> 7000)
  assert.strictEqual(checkout.apply_discounts_ordered(10_000, 20, 1000, false), 7000);
  assert.strictEqual(
    checkout.apply_discounts_ordered(10_000, 20, 1000, false),
    checkout.apply_stacked_discounts(10_000, 20, 1000)
  );

  // coupon_first = true: coupon first (10000 - 1000 = 9000), then 20% off (9000 - 1800 = 7200)
  assert.strictEqual(checkout.apply_discounts_ordered(10_000, 20, 1000, true), 7200);

  // coupon exceeds subtotal when coupon_first = true -> clamped to 0, then pct on 0 = 0
  assert.strictEqual(checkout.apply_discounts_ordered(500, 25, 1000, true), 0);

  // rounding edge case
  // subtotal=1001, pct=15, coupon=100
  // coupon_first=true: after_coupon=901, discount=floor(901*15/100)=135, result=766
  assert.strictEqual(checkout.apply_discounts_ordered(1001, 15, 100, true), 766);
  // coupon_first=false: after_pct=1001-floor(1001*15/100)=1001-150=851, after_coupon=751
  assert.strictEqual(checkout.apply_discounts_ordered(1001, 15, 100, false), 751);
  assert.strictEqual(checkout.apply_stacked_discounts(1001, 15, 100), 751);
});

// Ticket 15 — BOGO Half-Off Promotion
test("Ticket 15: bogo_half_off_total calculation and invariants", () => {
  // qty = 1 -> no discounted item
  assert.strictEqual(checkout.bogo_half_off_total(1000, 1), 1000);
  // qty = 2 -> 1 item at 500 off -> 1500
  assert.strictEqual(checkout.bogo_half_off_total(1000, 2), 1500);
  // qty = 3 -> 1 item at 500 off -> 2500
  assert.strictEqual(checkout.bogo_half_off_total(1000, 3), 2500);
  // qty = 4 -> 2 items at 500 off -> 3000
  assert.strictEqual(checkout.bogo_half_off_total(1000, 4), 3000);
  // odd unit_cents: floor(999 / 2) = 499 savings per discounted item
  assert.strictEqual(checkout.bogo_half_off_total(999, 2), 1998 - 499);
  assert.strictEqual(checkout.bogo_half_off_total(1, 2), 2); // floor(1/2) = 0
  assert.strictEqual(checkout.bogo_half_off_total(0, 5), 0);

  // check invariants across sample cases
  for (const [u, q] of [
    [1, 1],
    [1, 10],
    [999, 7],
    [100_000, 10_000],
  ]) {
    const gross = u * q;
    const res = checkout.bogo_half_off_total(u, q);
    assert.ok(res <= gross);
    assert.ok(res >= Math.floor(gross / 2));
  }

  // overflow precondition
  assert.throws(() => checkout.bogo_half_off_total(100_001, 10_000), RangeError);
});

// Ticket 16 — Proportional Refund Allocation (Card First, Then Gift Card)
test("Ticket 16: allocate_refund card-first and conservation", () => {
  // refund <= card_charge
  assert.deepStrictEqual(checkout.allocate_refund(1500, 1000, 3000), {
    to_card: 1500,
    to_gift: 0,
  });
  // refund > card_charge spills to gift
  assert.deepStrictEqual(checkout.allocate_refund(3500, 1000, 3000), {
    to_card: 3000,
    to_gift: 500,
  });
  // full refund
  assert.deepStrictEqual(checkout.allocate_refund(4000, 1000, 3000), {
    to_card: 3000,
    to_gift: 1000,
  });
  // zero refund
  assert.deepStrictEqual(checkout.allocate_refund(0, 1000, 3000), {
    to_card: 0,
    to_gift: 0,
  });
  // zero card_charge
  assert.deepStrictEqual(checkout.allocate_refund(800, 1000, 0), {
    to_card: 0,
    to_gift: 800,
  });
  // large OrderTotal up to 2_000_000_000
  const large = checkout.allocate_refund(1_500_000_000, 1_000_000_000, 1_000_000_000);
  assert.deepStrictEqual(large, {
    to_card: 1_000_000_000,
    to_gift: 500_000_000,
  });
  assert.strictEqual(large.to_card + large.to_gift, 1_500_000_000);

  // precondition violations
  assert.throws(() => checkout.allocate_refund(4001, 1000, 3000), RangeError);
  assert.throws(
    () => checkout.allocate_refund(100, 1_500_000_000, 1_000_000_000),
    RangeError
  );
});

// Ticket 17 — Idempotent Refund Ledger
test("Ticket 17: record_refund_tx idempotency and immutability", () => {
  const empty = {};
  const r1 = checkout.record_refund_tx(empty, "rf_001", 2500);
  assert.deepStrictEqual(r1, { ok: true, value: { rf_001: 2500 } });
  // original map must not be mutated
  assert.deepStrictEqual(empty, {});

  const r2 = checkout.record_refund_tx(r1.value, "rf_002", 1000);
  assert.deepStrictEqual(r2, {
    ok: true,
    value: { rf_001: 2500, rf_002: 1000 },
  });
  assert.deepStrictEqual(r1.value, { rf_001: 2500 });

  // duplicate refund_id
  const dup = checkout.record_refund_tx(r2.value, "rf_001", 999);
  assert.deepStrictEqual(dup, { ok: false, error: "duplicate refund_id" });

  // Object.prototype key should not false-positive
  const protoKey = checkout.record_refund_tx(r2.value, "toString", 500);
  assert.strictEqual(protoKey.ok, true);
  assert.strictEqual(protoKey.value.toString, 500);
});

// Ticket 18 — Gift Card Expiration Check
test("Ticket 18: validate_gift_card_expiry", () => {
  assert.deepStrictEqual(checkout.validate_gift_card_expiry(1_700_000_001, 1_700_000_000), {
    ok: true,
    value: true,
  });
  assert.deepStrictEqual(checkout.validate_gift_card_expiry(1_700_000_000, 1_700_000_000), {
    ok: false,
    error: "gift card expired",
  });
  assert.deepStrictEqual(checkout.validate_gift_card_expiry(1_699_999_999, 1_700_000_000), {
    ok: false,
    error: "gift card expired",
  });
  assert.deepStrictEqual(checkout.validate_gift_card_expiry(0, -1), {
    ok: true,
    value: true,
  });
  assert.deepStrictEqual(checkout.validate_gift_card_expiry(-10, -5), {
    ok: false,
    error: "gift card expired",
  });
});

// Ticket 19 — Store Credit Wallet
test("Ticket 19: apply_store_credit conservation and boundaries", () => {
  assert.deepStrictEqual(checkout.apply_store_credit(5000, 3000), {
    credit_used: 3000,
    remaining_due: 2000,
    credit_after: 0,
  });
  assert.deepStrictEqual(checkout.apply_store_credit(5000, 8000), {
    credit_used: 5000,
    remaining_due: 0,
    credit_after: 3000,
  });
  assert.deepStrictEqual(checkout.apply_store_credit(0, 5000), {
    credit_used: 0,
    remaining_due: 0,
    credit_after: 5000,
  });
  assert.deepStrictEqual(checkout.apply_store_credit(2_000_000_000, 1_000_000_000), {
    credit_used: 1_000_000_000,
    remaining_due: 1_000_000_000,
    credit_after: 0,
  });
  for (const [total, credit] of [
    [0, 0],
    [1234, 567],
    [567, 1234],
    [2_000_000_000, 1_000_000_000],
  ]) {
    const res = checkout.apply_store_credit(total, credit);
    assert.strictEqual(res.credit_used + res.remaining_due, total);
    assert.strictEqual(res.credit_used + res.credit_after, credit);
  }
  assert.throws(() => checkout.apply_store_credit(-1, 100), RangeError);
  assert.throws(() => checkout.apply_store_credit(100, 1_000_000_001), RangeError);
});

// Ticket 20 — Tiered Bulk Quantity Discount
test("Ticket 20: bulk_discount_pct tiers and boundaries", () => {
  assert.strictEqual(checkout.bulk_discount_pct(1), 0);
  assert.strictEqual(checkout.bulk_discount_pct(4), 0);
  assert.strictEqual(checkout.bulk_discount_pct(5), 5);
  assert.strictEqual(checkout.bulk_discount_pct(19), 5);
  assert.strictEqual(checkout.bulk_discount_pct(20), 10);
  assert.strictEqual(checkout.bulk_discount_pct(99), 10);
  assert.strictEqual(checkout.bulk_discount_pct(100), 15);
  assert.strictEqual(checkout.bulk_discount_pct(10_000), 15);
  assert.throws(() => checkout.bulk_discount_pct(0), RangeError);
  assert.throws(() => checkout.bulk_discount_pct(10_001), RangeError);
});

// Ticket 21 — Restocking Fee on Non-Defective Returns
test("Ticket 21: net_return_refund defective, non-defective, and conservation", () => {
  assert.deepStrictEqual(checkout.net_return_refund(10_000, true), {
    restock_fee: 0,
    refund_to_customer: 10_000,
  });
  assert.deepStrictEqual(checkout.net_return_refund(10_000, false), {
    restock_fee: 1500,
    refund_to_customer: 8500,
  });
  // floor division check: floor(999 * 15 / 100) = 149
  assert.deepStrictEqual(checkout.net_return_refund(999, false), {
    restock_fee: 149,
    refund_to_customer: 850,
  });
  assert.deepStrictEqual(checkout.net_return_refund(0, false), {
    restock_fee: 0,
    refund_to_customer: 0,
  });
  assert.deepStrictEqual(checkout.net_return_refund(2_000_000_000, false), {
    restock_fee: 300_000_000,
    refund_to_customer: 1_700_000_000,
  });
  for (const paid of [0, 1, 7, 999, 10_000, 2_000_000_000]) {
    for (const def of [true, false]) {
      const res = checkout.net_return_refund(paid, def);
      assert.strictEqual(res.restock_fee + res.refund_to_customer, paid);
    }
  }
  assert.throws(() => checkout.net_return_refund(-1, false), RangeError);
  assert.throws(() => checkout.net_return_refund(2_000_000_001, true), RangeError);
});

// Ticket 22 — Promotional Cap on Stacked Savings
test("Ticket 22: capped_checkout_discount cap, floor division, and invariants", () => {
  assert.strictEqual(checkout.capped_checkout_discount(10_000, 4000, 30), 3000);
  assert.strictEqual(checkout.capped_checkout_discount(10_000, 2000, 30), 2000);
  assert.strictEqual(checkout.capped_checkout_discount(999, 500, 25), 249);
  assert.strictEqual(checkout.capped_checkout_discount(10_000, 5000, 0), 0);
  assert.strictEqual(checkout.capped_checkout_discount(10_000, 15_000, 100), 10_000);
  for (const [sub, raw, pct] of [
    [0, 0, 0],
    [999, 500, 33],
    [1_000_000_000, 1_000_000_000, 100],
    [1_000_000_000, 100, 50],
  ]) {
    const pct_cap = Math.floor((sub * pct) / 100);
    const res = checkout.capped_checkout_discount(sub, raw, pct);
    assert.ok(res <= raw);
    assert.ok(res <= pct_cap);
    assert.ok(res <= sub);
  }
  assert.throws(() => checkout.capped_checkout_discount(1000, 100, 101), RangeError);
  assert.throws(() => checkout.capped_checkout_discount(-1, 100, 10), RangeError);
});

// Ticket 23 — Single-Use Coupon Ledger
test("Ticket 23: redeem_coupon_once single-use, immutability, and frame preservation", () => {
  const empty = {};
  const r1 = checkout.redeem_coupon_once(empty, "SAVE10", 1001);
  assert.deepStrictEqual(r1, { ok: true, value: { SAVE10: 1001 } });
  // original map must not be mutated
  assert.deepStrictEqual(empty, {});

  const r2 = checkout.redeem_coupon_once(r1.value, "WELCOME20", 1002);
  assert.deepStrictEqual(r2, {
    ok: true,
    value: { SAVE10: 1001, WELCOME20: 1002 },
  });
  // previous map unchanged
  assert.deepStrictEqual(r1.value, { SAVE10: 1001 });
  // existing entry preserved
  assert.strictEqual(r2.value.SAVE10, 1001);

  // duplicate coupon rejected
  const dup = checkout.redeem_coupon_once(r2.value, "SAVE10", 1003);
  assert.deepStrictEqual(dup, { ok: false, error: "coupon already redeemed" });

  // Object.prototype key should not false-positive
  const protoKey = checkout.redeem_coupon_once(r2.value, "toString", 1004);
  assert.strictEqual(protoKey.ok, true);
  assert.strictEqual(protoKey.value.toString, 1004);
  assert.strictEqual(protoKey.value.SAVE10, 1001);
  assert.strictEqual(protoKey.value.WELCOME20, 1002);
});

// Ticket 24 — Three-Way Payment Split
test("Ticket 24: split_payment_three_way ordering and conservation", () => {
  // Credit covers all
  assert.deepStrictEqual(checkout.split_payment_three_way(5000, 7000, 3000), {
    credit_used: 5000,
    gift_used: 0,
    card_charge: 0,
    credit_after: 2000,
    gift_after: 3000,
  });
  // Credit + gift cover all
  assert.deepStrictEqual(checkout.split_payment_three_way(5000, 2000, 4000), {
    credit_used: 2000,
    gift_used: 3000,
    card_charge: 0,
    credit_after: 0,
    gift_after: 1000,
  });
  // All three used
  assert.deepStrictEqual(checkout.split_payment_three_way(10_000, 2500, 3500), {
    credit_used: 2500,
    gift_used: 3500,
    card_charge: 4000,
    credit_after: 0,
    gift_after: 0,
  });
  // Max OrderTotal = 2_000_000_000 with max credit + max gift
  assert.deepStrictEqual(
    checkout.split_payment_three_way(2_000_000_000, 1_000_000_000, 1_000_000_000),
    {
      credit_used: 1_000_000_000,
      gift_used: 1_000_000_000,
      card_charge: 0,
      credit_after: 0,
      gift_after: 0,
    }
  );
  // Conservation across cases
  for (const [total, credit, gift] of [
    [0, 0, 0],
    [0, 500, 500],
    [1000, 0, 0],
    [1000, 300, 400],
    [1000, 300, 900],
    [2_000_000_000, 500_000_000, 700_000_000],
  ]) {
    const res = checkout.split_payment_three_way(total, credit, gift);
    assert.strictEqual(res.credit_used + res.gift_used + res.card_charge, total);
    assert.strictEqual(res.credit_used + res.credit_after, credit);
    assert.strictEqual(res.gift_used + res.gift_after, gift);
  }
  assert.throws(() => checkout.split_payment_three_way(-1, 0, 0), RangeError);
  assert.throws(() => checkout.split_payment_three_way(100, 0, 1_000_000_001), RangeError);
});

console.log(`All ${passed} unit test suites passed.`);
