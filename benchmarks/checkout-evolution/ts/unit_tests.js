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

console.log(`All ${passed} unit test suites passed.`);
