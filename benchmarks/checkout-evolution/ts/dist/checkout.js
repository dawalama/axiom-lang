"use strict";
// E-Commerce Checkout & Loyalty Cart Engine (Tickets 1–24)
// All monetary values are integer cents (Money: 0..=1_000_000_000, OrderTotal: 0..=2_000_000_000).
// All divisions use integer floor division.
Object.defineProperty(exports, "__esModule", { value: true });
exports.VIP_TIER_MID_THRESHOLD = exports.VIP_TIER_HIGH_THRESHOLD = exports.EXPRESS_SHIPPING_CENTS = exports.STANDARD_SHIPPING_CENTS = exports.FREE_SHIPPING_THRESHOLD = exports.MAX_SKU_BYTES = exports.MIN_SKU_BYTES = exports.TAX_BPS_DENOM = exports.MAX_TAX_BPS = exports.MAX_PCT = exports.MAX_QTY = exports.MIN_QTY = exports.MAX_ORDER_TOTAL = exports.MAX_MONEY = void 0;
exports.line_total = line_total;
exports.apply_pct_discount = apply_pct_discount;
exports.apply_fixed_coupon = apply_fixed_coupon;
exports.apply_stacked_discounts = apply_stacked_discounts;
exports.shipping_cost = shipping_cost;
exports.compute_tax = compute_tax;
exports.checkout_quote = checkout_quote;
exports.apply_gift_card = apply_gift_card;
exports.earn_points = earn_points;
exports.redeem_points = redeem_points;
exports.process_refund = process_refund;
exports.parse_checkout_request_json = parse_checkout_request_json;
exports.vip_discount_pct = vip_discount_pct;
exports.jurisdiction_tax_bps = jurisdiction_tax_bps;
exports.apply_discounts_ordered = apply_discounts_ordered;
exports.bogo_half_off_total = bogo_half_off_total;
exports.allocate_refund = allocate_refund;
exports.record_refund_tx = record_refund_tx;
exports.validate_gift_card_expiry = validate_gift_card_expiry;
exports.apply_store_credit = apply_store_credit;
exports.bulk_discount_pct = bulk_discount_pct;
exports.net_return_refund = net_return_refund;
exports.capped_checkout_discount = capped_checkout_discount;
exports.redeem_coupon_once = redeem_coupon_once;
exports.split_payment_three_way = split_payment_three_way;
exports.MAX_MONEY = 1_000_000_000;
exports.MAX_ORDER_TOTAL = 2_000_000_000;
exports.MIN_QTY = 1;
exports.MAX_QTY = 10_000;
exports.MAX_PCT = 100;
exports.MAX_TAX_BPS = 2_500;
exports.TAX_BPS_DENOM = 10_000;
exports.MIN_SKU_BYTES = 1;
exports.MAX_SKU_BYTES = 64;
exports.FREE_SHIPPING_THRESHOLD = 5_000;
exports.STANDARD_SHIPPING_CENTS = 799;
exports.EXPRESS_SHIPPING_CENTS = 1_999;
exports.VIP_TIER_HIGH_THRESHOLD = 20_000;
exports.VIP_TIER_MID_THRESHOLD = 10_000;
function isIntInRange(value, min, max) {
    return (typeof value === "number" &&
        Number.isInteger(value) &&
        value >= min &&
        value <= max);
}
function assertIntInRange(name, value, min, max) {
    if (!isIntInRange(value, min, max)) {
        throw new RangeError(`${name} must be an integer in ${min}..=${max}`);
    }
}
function assertNonNegativeInt(name, value) {
    if (typeof value !== "number" || !Number.isInteger(value) || value < 0) {
        throw new RangeError(`${name} must be a non-negative integer`);
    }
}
function utf8ByteLength(str) {
    let bytes = 0;
    for (let i = 0; i < str.length; i++) {
        const code = str.charCodeAt(i);
        if (code <= 0x7f) {
            bytes += 1;
        }
        else if (code <= 0x7ff) {
            bytes += 2;
        }
        else if (code >= 0xd800 && code <= 0xdbff) {
            if (i + 1 < str.length) {
                const next = str.charCodeAt(i + 1);
                if (next >= 0xdc00 && next <= 0xdfff) {
                    bytes += 4;
                    i += 1;
                    continue;
                }
            }
            bytes += 3;
        }
        else {
            bytes += 3;
        }
    }
    return bytes;
}
// Ticket 1 — Line Item Subtotal
function line_total(unit_cents, qty) {
    assertIntInRange("unit_cents", unit_cents, 0, exports.MAX_MONEY);
    assertIntInRange("qty", qty, exports.MIN_QTY, exports.MAX_QTY);
    const total = unit_cents * qty;
    if (total > exports.MAX_MONEY) {
        throw new RangeError(`line total (${total}) exceeds maximum Money (${exports.MAX_MONEY})`);
    }
    return total;
}
// Ticket 2 — Percentage Discount
function apply_pct_discount(subtotal, pct) {
    assertIntInRange("subtotal", subtotal, 0, exports.MAX_MONEY);
    assertIntInRange("pct", pct, 0, exports.MAX_PCT);
    const discount = Math.floor((subtotal * pct) / 100);
    return subtotal - discount;
}
// Ticket 3 — Fixed-Amount Coupon
function apply_fixed_coupon(subtotal, coupon_cents) {
    assertIntInRange("subtotal", subtotal, 0, exports.MAX_MONEY);
    assertIntInRange("coupon_cents", coupon_cents, 0, exports.MAX_MONEY);
    if (coupon_cents >= subtotal) {
        return 0;
    }
    return subtotal - coupon_cents;
}
function applyDiscountPipeline(subtotal, spec) {
    const afterPct = apply_pct_discount(subtotal, spec.pct);
    return apply_fixed_coupon(afterPct, spec.coupon_cents);
}
function apply_stacked_discounts(subtotal, pct, coupon_cents) {
    return applyDiscountPipeline(subtotal, { pct, coupon_cents });
}
// Ticket 5 — Tiered Shipping with Free-Shipping Threshold
function shipping_cost(discounted_subtotal, is_express) {
    assertIntInRange("discounted_subtotal", discounted_subtotal, 0, exports.MAX_MONEY);
    if (discounted_subtotal === 0) {
        return 0;
    }
    if (is_express) {
        return exports.EXPRESS_SHIPPING_CENTS;
    }
    if (discounted_subtotal >= exports.FREE_SHIPPING_THRESHOLD) {
        return 0;
    }
    return exports.STANDARD_SHIPPING_CENTS;
}
// Ticket 6 — Sales Tax in Basis Points
function compute_tax(taxable_amount, tax_bps) {
    assertIntInRange("taxable_amount", taxable_amount, 0, exports.MAX_MONEY);
    assertIntInRange("tax_bps", tax_bps, 0, exports.MAX_TAX_BPS);
    return Math.floor((taxable_amount * tax_bps) / exports.TAX_BPS_DENOM);
}
function buildQuote(input) {
    const discounted = applyDiscountPipeline(input.subtotal, input.discount);
    const shipping = shipping_cost(discounted, input.is_express);
    const tax = compute_tax(discounted, input.tax_bps);
    const total = discounted + shipping + tax;
    return { discounted, shipping, tax, total };
}
function checkout_quote(subtotal, pct, coupon_cents, tax_bps, is_express) {
    return buildQuote({
        subtotal,
        discount: { pct, coupon_cents },
        tax_bps,
        is_express,
    });
}
// Ticket 8 — Gift Card Split Payment
function apply_gift_card(total, gift_balance) {
    assertNonNegativeInt("total", total);
    assertIntInRange("gift_balance", gift_balance, 0, exports.MAX_MONEY);
    const gift_used = Math.min(total, gift_balance);
    const card_charge = total - gift_used;
    const gift_remaining = gift_balance - gift_used;
    return { gift_used, card_charge, gift_remaining };
}
// Ticket 9 — Loyalty Points Earning & Redemption Cap
function earn_points(card_charge) {
    assertNonNegativeInt("card_charge", card_charge);
    return Math.floor(card_charge / 100);
}
function redeem_points(total, points) {
    assertNonNegativeInt("total", total);
    assertNonNegativeInt("points", points);
    return Math.min(points, Math.floor(total / 2));
}
// Ticket 10 — Partial Refund with Cumulative Cap
function process_refund(paid_total, already_refunded, refund_request) {
    if (!isIntInRange(paid_total, 0, exports.MAX_MONEY)) {
        return {
            ok: false,
            error: `paid_total must be an integer in 0..=${exports.MAX_MONEY}`,
        };
    }
    if (!isIntInRange(already_refunded, 0, exports.MAX_MONEY)) {
        return {
            ok: false,
            error: `already_refunded must be an integer in 0..=${exports.MAX_MONEY}`,
        };
    }
    if (!isIntInRange(refund_request, 0, exports.MAX_MONEY)) {
        return {
            ok: false,
            error: `refund_request must be an integer in 0..=${exports.MAX_MONEY}`,
        };
    }
    if (already_refunded > paid_total) {
        return {
            ok: false,
            error: "already_refunded cannot exceed paid_total",
        };
    }
    if (refund_request === 0) {
        return {
            ok: false,
            error: "refund_request must be greater than 0",
        };
    }
    const refundable = paid_total - already_refunded;
    if (refund_request > refundable) {
        return {
            ok: false,
            error: "refund_request exceeds remaining refundable amount",
        };
    }
    const new_refunded = already_refunded + refund_request;
    const remaining_refundable = paid_total - new_refunded;
    return {
        ok: true,
        value: { new_refunded, remaining_refundable },
    };
}
// Ticket 11 — JSON Checkout Request Trust Boundary
function hasOwn(obj, key) {
    return Object.prototype.hasOwnProperty.call(obj, key);
}
function parse_checkout_request_json(raw) {
    if (typeof raw !== "string") {
        return { ok: false, error: "input must be a JSON string" };
    }
    let parsed;
    try {
        parsed = JSON.parse(raw);
    }
    catch (err) {
        const msg = err instanceof Error ? err.message : "invalid JSON";
        return { ok: false, error: `JSON parse error: ${msg}` };
    }
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
        return { ok: false, error: "checkout request must be a JSON object" };
    }
    const obj = parsed;
    if (!hasOwn(obj, "sku") || typeof obj.sku !== "string") {
        return { ok: false, error: "sku must be a string" };
    }
    const skuBytes = utf8ByteLength(obj.sku);
    if (skuBytes < exports.MIN_SKU_BYTES || skuBytes > exports.MAX_SKU_BYTES) {
        return {
            ok: false,
            error: `sku UTF-8 byte length must be in ${exports.MIN_SKU_BYTES}..=${exports.MAX_SKU_BYTES}`,
        };
    }
    if (!hasOwn(obj, "unit_cents") || !isIntInRange(obj.unit_cents, 0, exports.MAX_MONEY)) {
        return {
            ok: false,
            error: `unit_cents must be an integer in 0..=${exports.MAX_MONEY}`,
        };
    }
    if (!hasOwn(obj, "qty") || !isIntInRange(obj.qty, exports.MIN_QTY, exports.MAX_QTY)) {
        return {
            ok: false,
            error: `qty must be an integer in ${exports.MIN_QTY}..=${exports.MAX_QTY}`,
        };
    }
    if (!hasOwn(obj, "pct") || !isIntInRange(obj.pct, 0, exports.MAX_PCT)) {
        return {
            ok: false,
            error: `pct must be an integer in 0..=${exports.MAX_PCT}`,
        };
    }
    if (!hasOwn(obj, "coupon_cents") ||
        !isIntInRange(obj.coupon_cents, 0, exports.MAX_MONEY)) {
        return {
            ok: false,
            error: `coupon_cents must be an integer in 0..=${exports.MAX_MONEY}`,
        };
    }
    if (!hasOwn(obj, "tax_bps") || !isIntInRange(obj.tax_bps, 0, exports.MAX_TAX_BPS)) {
        return {
            ok: false,
            error: `tax_bps must be an integer in 0..=${exports.MAX_TAX_BPS}`,
        };
    }
    if (!hasOwn(obj, "is_express") || typeof obj.is_express !== "boolean") {
        return { ok: false, error: "is_express must be a boolean" };
    }
    return {
        ok: true,
        value: {
            sku: obj.sku,
            unit_cents: obj.unit_cents,
            qty: obj.qty,
            pct: obj.pct,
            coupon_cents: obj.coupon_cents,
            tax_bps: obj.tax_bps,
            is_express: obj.is_express,
        },
    };
}
// Ticket 12 — VIP Tiered Discount
function vip_discount_pct(subtotal) {
    assertIntInRange("subtotal", subtotal, 0, exports.MAX_MONEY);
    if (subtotal >= exports.VIP_TIER_HIGH_THRESHOLD) {
        return 20;
    }
    if (subtotal >= exports.VIP_TIER_MID_THRESHOLD) {
        return 10;
    }
    return 5;
}
// Ticket 13 — Jurisdiction-Specific Tax Policy
function jurisdiction_tax_bps(region_code) {
    switch (region_code) {
        case "US-CA":
            return { ok: true, value: 825 };
        case "US-NY":
            return { ok: true, value: 888 };
        case "US-OR":
            return { ok: true, value: 0 };
        case "EU-DE":
            return { ok: true, value: 1900 };
        default:
            return { ok: false, error: "unsupported tax jurisdiction" };
    }
}
// Ticket 14 — Configurable Discount Ordering
function apply_discounts_ordered(subtotal, pct, coupon_cents, coupon_first) {
    if (!coupon_first) {
        return apply_stacked_discounts(subtotal, pct, coupon_cents);
    }
    const after_coupon = apply_fixed_coupon(subtotal, coupon_cents);
    return apply_pct_discount(after_coupon, pct);
}
// Ticket 15 — Buy-One-Get-One (BOGO) Half-Off Promotion
function bogo_half_off_total(unit_cents, qty) {
    assertIntInRange("unit_cents", unit_cents, 0, exports.MAX_MONEY);
    assertIntInRange("qty", qty, exports.MIN_QTY, exports.MAX_QTY);
    const gross = unit_cents * qty;
    if (gross > exports.MAX_MONEY) {
        throw new RangeError(`line total (${gross}) exceeds maximum Money (${exports.MAX_MONEY})`);
    }
    const discounted_items = Math.floor(qty / 2);
    const savings_per_item = Math.floor(unit_cents / 2);
    return gross - discounted_items * savings_per_item;
}
// Ticket 16 — Proportional Refund Allocation (Card First, Then Gift Card)
function allocate_refund(refund_amount, gift_used, card_charge) {
    assertIntInRange("refund_amount", refund_amount, 0, exports.MAX_ORDER_TOTAL);
    assertIntInRange("gift_used", gift_used, 0, exports.MAX_ORDER_TOTAL);
    assertIntInRange("card_charge", card_charge, 0, exports.MAX_ORDER_TOTAL);
    const paid_total = gift_used + card_charge;
    if (paid_total > exports.MAX_ORDER_TOTAL) {
        throw new RangeError(`gift_used + card_charge (${paid_total}) exceeds maximum OrderTotal (${exports.MAX_ORDER_TOTAL})`);
    }
    if (refund_amount > paid_total) {
        throw new RangeError(`refund_amount (${refund_amount}) exceeds gift_used + card_charge (${paid_total})`);
    }
    const to_card = Math.min(refund_amount, card_charge);
    const to_gift = refund_amount - to_card;
    return { to_card, to_gift };
}
// Ticket 17 — Idempotent Refund Ledger
function record_refund_tx(seen, refund_id, amount) {
    if (!isIntInRange(amount, 0, exports.MAX_ORDER_TOTAL)) {
        return {
            ok: false,
            error: `amount must be an integer in 0..=${exports.MAX_ORDER_TOTAL}`,
        };
    }
    if (hasOwn(seen, refund_id)) {
        return { ok: false, error: "duplicate refund_id" };
    }
    return {
        ok: true,
        value: { ...seen, [refund_id]: amount },
    };
}
// Ticket 18 — Gift Card Expiration Check
function validate_gift_card_expiry(expires_at_unix, now_unix) {
    if (expires_at_unix <= now_unix) {
        return { ok: false, error: "gift card expired" };
    }
    return { ok: true, value: true };
}
// Ticket 19 — Store Credit Wallet
function apply_store_credit(total, credit_balance) {
    assertIntInRange("total", total, 0, exports.MAX_ORDER_TOTAL);
    assertIntInRange("credit_balance", credit_balance, 0, exports.MAX_MONEY);
    const credit_used = Math.min(total, credit_balance);
    const remaining_due = total - credit_used;
    const credit_after = credit_balance - credit_used;
    return { credit_used, remaining_due, credit_after };
}
// Ticket 20 — Tiered Bulk Quantity Discount
function bulk_discount_pct(qty) {
    assertIntInRange("qty", qty, exports.MIN_QTY, exports.MAX_QTY);
    if (qty >= 100) {
        return 15;
    }
    if (qty >= 20) {
        return 10;
    }
    if (qty >= 5) {
        return 5;
    }
    return 0;
}
// Ticket 21 — Restocking Fee on Non-Defective Returns
function net_return_refund(item_paid, is_defective) {
    assertIntInRange("item_paid", item_paid, 0, exports.MAX_ORDER_TOTAL);
    if (is_defective) {
        return { restock_fee: 0, refund_to_customer: item_paid };
    }
    const restock_fee = Math.floor((item_paid * 15) / 100);
    const refund_to_customer = item_paid - restock_fee;
    return { restock_fee, refund_to_customer };
}
// Ticket 22 — Promotional Cap on Stacked Savings
function capped_checkout_discount(subtotal, raw_discount, max_discount_pct) {
    assertIntInRange("subtotal", subtotal, 0, exports.MAX_MONEY);
    assertIntInRange("raw_discount", raw_discount, 0, exports.MAX_MONEY);
    assertIntInRange("max_discount_pct", max_discount_pct, 0, exports.MAX_PCT);
    const pct_cap = Math.floor((subtotal * max_discount_pct) / 100);
    return Math.min(raw_discount, pct_cap);
}
// Ticket 23 — Single-Use Coupon Ledger (with Frame Preservation)
function redeem_coupon_once(used, code, order_id) {
    if (typeof order_id !== "number" || !Number.isInteger(order_id) || order_id < 0) {
        return { ok: false, error: "order_id must be a non-negative integer" };
    }
    if (hasOwn(used, code)) {
        return { ok: false, error: "coupon already redeemed" };
    }
    return {
        ok: true,
        value: { ...used, [code]: order_id },
    };
}
// Ticket 24 — Three-Way Payment Split (Store Credit -> Gift Card -> Credit Card)
function split_payment_three_way(total, credit_balance, gift_balance) {
    const creditSplit = apply_store_credit(total, credit_balance);
    const giftSplit = apply_gift_card(creditSplit.remaining_due, gift_balance);
    return {
        credit_used: creditSplit.credit_used,
        gift_used: giftSplit.gift_used,
        card_charge: giftSplit.card_charge,
        credit_after: creditSplit.credit_after,
        gift_after: giftSplit.gift_remaining,
    };
}
