// E-Commerce Checkout & Loyalty Cart Engine (Tickets 1–24)
// All monetary values are integer cents (Money: 0..=1_000_000_000, OrderTotal: 0..=2_000_000_000).
// All divisions use integer floor division.

export const MAX_MONEY = 1_000_000_000;
export const MAX_ORDER_TOTAL = 2_000_000_000;
export const MIN_QTY = 1;
export const MAX_QTY = 10_000;
export const MAX_PCT = 100;
export const MAX_TAX_BPS = 2_500;
export const TAX_BPS_DENOM = 10_000;
export const MIN_SKU_BYTES = 1;
export const MAX_SKU_BYTES = 64;

export const FREE_SHIPPING_THRESHOLD = 5_000;
export const STANDARD_SHIPPING_CENTS = 799;
export const EXPRESS_SHIPPING_CENTS = 1_999;

export const VIP_TIER_HIGH_THRESHOLD = 20_000;
export const VIP_TIER_MID_THRESHOLD = 10_000;

export type Money = number;
export type OrderTotal = number;
export type Qty = number;
export type Pct = number;
export type TaxBps = number;
export type Sku = string;

export interface Quote {
  discounted: Money;
  shipping: Money;
  tax: Money;
  total: Money;
}

export interface PaymentSplit {
  gift_used: Money;
  card_charge: Money;
  gift_remaining: Money;
}

export interface RefundOut {
  new_refunded: Money;
  remaining_refundable: Money;
}

export interface RefundSplit {
  to_card: OrderTotal;
  to_gift: OrderTotal;
}

export interface CreditSplit {
  credit_used: Money;
  remaining_due: OrderTotal;
  credit_after: Money;
}

export interface ReturnCalc {
  restock_fee: OrderTotal;
  refund_to_customer: OrderTotal;
}

export interface ThreeWaySplit {
  credit_used: Money;
  gift_used: Money;
  card_charge: OrderTotal;
  credit_after: Money;
  gift_after: Money;
}

export interface CheckoutRequest {
  sku: Sku;
  unit_cents: Money;
  qty: Qty;
  pct: Pct;
  coupon_cents: Money;
  tax_bps: TaxBps;
  is_express: boolean;
}

export type Result<T, E = string> =
  | { ok: true; value: T }
  | { ok: false; error: E };

function isIntInRange(value: unknown, min: number, max: number): value is number {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= min &&
    value <= max
  );
}

function assertIntInRange(
  name: string,
  value: number,
  min: number,
  max: number
): void {
  if (!isIntInRange(value, min, max)) {
    throw new RangeError(`${name} must be an integer in ${min}..=${max}`);
  }
}

function assertNonNegativeInt(name: string, value: number): void {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0) {
    throw new RangeError(`${name} must be a non-negative integer`);
  }
}

function utf8ByteLength(str: string): number {
  let bytes = 0;
  for (let i = 0; i < str.length; i++) {
    const code = str.charCodeAt(i);
    if (code <= 0x7f) {
      bytes += 1;
    } else if (code <= 0x7ff) {
      bytes += 2;
    } else if (code >= 0xd800 && code <= 0xdbff) {
      if (i + 1 < str.length) {
        const next = str.charCodeAt(i + 1);
        if (next >= 0xdc00 && next <= 0xdfff) {
          bytes += 4;
          i += 1;
          continue;
        }
      }
      bytes += 3;
    } else {
      bytes += 3;
    }
  }
  return bytes;
}

// Ticket 1 — Line Item Subtotal
export function line_total(unit_cents: Money, qty: Qty): Money {
  assertIntInRange("unit_cents", unit_cents, 0, MAX_MONEY);
  assertIntInRange("qty", qty, MIN_QTY, MAX_QTY);
  const total = unit_cents * qty;
  if (total > MAX_MONEY) {
    throw new RangeError(
      `line total (${total}) exceeds maximum Money (${MAX_MONEY})`
    );
  }
  return total;
}

// Ticket 2 — Percentage Discount
export function apply_pct_discount(subtotal: Money, pct: Pct): Money {
  assertIntInRange("subtotal", subtotal, 0, MAX_MONEY);
  assertIntInRange("pct", pct, 0, MAX_PCT);
  const discount = Math.floor((subtotal * pct) / 100);
  return subtotal - discount;
}

// Ticket 3 — Fixed-Amount Coupon
export function apply_fixed_coupon(
  subtotal: Money,
  coupon_cents: Money
): Money {
  assertIntInRange("subtotal", subtotal, 0, MAX_MONEY);
  assertIntInRange("coupon_cents", coupon_cents, 0, MAX_MONEY);
  if (coupon_cents >= subtotal) {
    return 0;
  }
  return subtotal - coupon_cents;
}

// Ticket 4 & Ticket 12 — Stackable Discounts (Percentage first, then Fixed Coupon)
interface DiscountSpec {
  pct: Pct;
  coupon_cents: Money;
}

function applyDiscountPipeline(subtotal: Money, spec: DiscountSpec): Money {
  const afterPct = apply_pct_discount(subtotal, spec.pct);
  return apply_fixed_coupon(afterPct, spec.coupon_cents);
}

export function apply_stacked_discounts(
  subtotal: Money,
  pct: Pct,
  coupon_cents: Money
): Money {
  return applyDiscountPipeline(subtotal, { pct, coupon_cents });
}

// Ticket 5 — Tiered Shipping with Free-Shipping Threshold
export function shipping_cost(
  discounted_subtotal: Money,
  is_express: boolean
): Money {
  assertIntInRange("discounted_subtotal", discounted_subtotal, 0, MAX_MONEY);
  if (discounted_subtotal === 0) {
    return 0;
  }
  if (is_express) {
    return EXPRESS_SHIPPING_CENTS;
  }
  if (discounted_subtotal >= FREE_SHIPPING_THRESHOLD) {
    return 0;
  }
  return STANDARD_SHIPPING_CENTS;
}

// Ticket 6 — Sales Tax in Basis Points
export function compute_tax(taxable_amount: Money, tax_bps: TaxBps): Money {
  assertIntInRange("taxable_amount", taxable_amount, 0, MAX_MONEY);
  assertIntInRange("tax_bps", tax_bps, 0, MAX_TAX_BPS);
  return Math.floor((taxable_amount * tax_bps) / TAX_BPS_DENOM);
}

// Ticket 7 & Ticket 12 — Full Checkout Quote
interface QuoteInput {
  subtotal: Money;
  discount: DiscountSpec;
  tax_bps: TaxBps;
  is_express: boolean;
}

function buildQuote(input: QuoteInput): Quote {
  const discounted = applyDiscountPipeline(input.subtotal, input.discount);
  const shipping = shipping_cost(discounted, input.is_express);
  const tax = compute_tax(discounted, input.tax_bps);
  const total = discounted + shipping + tax;
  return { discounted, shipping, tax, total };
}

export function checkout_quote(
  subtotal: Money,
  pct: Pct,
  coupon_cents: Money,
  tax_bps: TaxBps,
  is_express: boolean
): Quote {
  return buildQuote({
    subtotal,
    discount: { pct, coupon_cents },
    tax_bps,
    is_express,
  });
}

// Ticket 8 — Gift Card Split Payment
export function apply_gift_card(
  total: Money,
  gift_balance: Money
): PaymentSplit {
  assertNonNegativeInt("total", total);
  assertIntInRange("gift_balance", gift_balance, 0, MAX_MONEY);
  const gift_used = Math.min(total, gift_balance);
  const card_charge = total - gift_used;
  const gift_remaining = gift_balance - gift_used;
  return { gift_used, card_charge, gift_remaining };
}

// Ticket 9 — Loyalty Points Earning & Redemption Cap
export function earn_points(card_charge: Money): number {
  assertNonNegativeInt("card_charge", card_charge);
  return Math.floor(card_charge / 100);
}

export function redeem_points(total: Money, points: number): number {
  assertNonNegativeInt("total", total);
  assertNonNegativeInt("points", points);
  return Math.min(points, Math.floor(total / 2));
}

// Ticket 10 — Partial Refund with Cumulative Cap
export function process_refund(
  paid_total: Money,
  already_refunded: Money,
  refund_request: Money
): Result<RefundOut> {
  if (!isIntInRange(paid_total, 0, MAX_MONEY)) {
    return {
      ok: false,
      error: `paid_total must be an integer in 0..=${MAX_MONEY}`,
    };
  }
  if (!isIntInRange(already_refunded, 0, MAX_MONEY)) {
    return {
      ok: false,
      error: `already_refunded must be an integer in 0..=${MAX_MONEY}`,
    };
  }
  if (!isIntInRange(refund_request, 0, MAX_MONEY)) {
    return {
      ok: false,
      error: `refund_request must be an integer in 0..=${MAX_MONEY}`,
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
function hasOwn(obj: Record<string, unknown>, key: string): boolean {
  return Object.prototype.hasOwnProperty.call(obj, key);
}

export function parse_checkout_request_json(
  raw: string
): Result<CheckoutRequest> {
  if (typeof raw !== "string") {
    return { ok: false, error: "input must be a JSON string" };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch (err) {
    const msg = err instanceof Error ? err.message : "invalid JSON";
    return { ok: false, error: `JSON parse error: ${msg}` };
  }

  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return { ok: false, error: "checkout request must be a JSON object" };
  }

  const obj = parsed as Record<string, unknown>;

  if (!hasOwn(obj, "sku") || typeof obj.sku !== "string") {
    return { ok: false, error: "sku must be a string" };
  }
  const skuBytes = utf8ByteLength(obj.sku);
  if (skuBytes < MIN_SKU_BYTES || skuBytes > MAX_SKU_BYTES) {
    return {
      ok: false,
      error: `sku UTF-8 byte length must be in ${MIN_SKU_BYTES}..=${MAX_SKU_BYTES}`,
    };
  }

  if (!hasOwn(obj, "unit_cents") || !isIntInRange(obj.unit_cents, 0, MAX_MONEY)) {
    return {
      ok: false,
      error: `unit_cents must be an integer in 0..=${MAX_MONEY}`,
    };
  }

  if (!hasOwn(obj, "qty") || !isIntInRange(obj.qty, MIN_QTY, MAX_QTY)) {
    return {
      ok: false,
      error: `qty must be an integer in ${MIN_QTY}..=${MAX_QTY}`,
    };
  }

  if (!hasOwn(obj, "pct") || !isIntInRange(obj.pct, 0, MAX_PCT)) {
    return {
      ok: false,
      error: `pct must be an integer in 0..=${MAX_PCT}`,
    };
  }

  if (
    !hasOwn(obj, "coupon_cents") ||
    !isIntInRange(obj.coupon_cents, 0, MAX_MONEY)
  ) {
    return {
      ok: false,
      error: `coupon_cents must be an integer in 0..=${MAX_MONEY}`,
    };
  }

  if (!hasOwn(obj, "tax_bps") || !isIntInRange(obj.tax_bps, 0, MAX_TAX_BPS)) {
    return {
      ok: false,
      error: `tax_bps must be an integer in 0..=${MAX_TAX_BPS}`,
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
export function vip_discount_pct(subtotal: Money): Pct {
  assertIntInRange("subtotal", subtotal, 0, MAX_MONEY);
  if (subtotal >= VIP_TIER_HIGH_THRESHOLD) {
    return 20;
  }
  if (subtotal >= VIP_TIER_MID_THRESHOLD) {
    return 10;
  }
  return 5;
}

// Ticket 13 — Jurisdiction-Specific Tax Policy
export function jurisdiction_tax_bps(
  region_code: string
): Result<number, string> {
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
export function apply_discounts_ordered(
  subtotal: Money,
  pct: Pct,
  coupon_cents: Money,
  coupon_first: boolean
): Money {
  if (!coupon_first) {
    return apply_stacked_discounts(subtotal, pct, coupon_cents);
  }
  const after_coupon = apply_fixed_coupon(subtotal, coupon_cents);
  return apply_pct_discount(after_coupon, pct);
}

// Ticket 15 — Buy-One-Get-One (BOGO) Half-Off Promotion
export function bogo_half_off_total(unit_cents: Money, qty: Qty): Money {
  assertIntInRange("unit_cents", unit_cents, 0, MAX_MONEY);
  assertIntInRange("qty", qty, MIN_QTY, MAX_QTY);
  const gross = unit_cents * qty;
  if (gross > MAX_MONEY) {
    throw new RangeError(
      `line total (${gross}) exceeds maximum Money (${MAX_MONEY})`
    );
  }
  const discounted_items = Math.floor(qty / 2);
  const savings_per_item = Math.floor(unit_cents / 2);
  return gross - discounted_items * savings_per_item;
}

// Ticket 16 — Proportional Refund Allocation (Card First, Then Gift Card)
export function allocate_refund(
  refund_amount: OrderTotal,
  gift_used: OrderTotal,
  card_charge: OrderTotal
): RefundSplit {
  assertIntInRange("refund_amount", refund_amount, 0, MAX_ORDER_TOTAL);
  assertIntInRange("gift_used", gift_used, 0, MAX_ORDER_TOTAL);
  assertIntInRange("card_charge", card_charge, 0, MAX_ORDER_TOTAL);
  const paid_total = gift_used + card_charge;
  if (paid_total > MAX_ORDER_TOTAL) {
    throw new RangeError(
      `gift_used + card_charge (${paid_total}) exceeds maximum OrderTotal (${MAX_ORDER_TOTAL})`
    );
  }
  if (refund_amount > paid_total) {
    throw new RangeError(
      `refund_amount (${refund_amount}) exceeds gift_used + card_charge (${paid_total})`
    );
  }
  const to_card = Math.min(refund_amount, card_charge);
  const to_gift = refund_amount - to_card;
  return { to_card, to_gift };
}

// Ticket 17 — Idempotent Refund Ledger
export function record_refund_tx(
  seen: Record<string, number>,
  refund_id: string,
  amount: OrderTotal
): Result<Record<string, number>, string> {
  if (!isIntInRange(amount, 0, MAX_ORDER_TOTAL)) {
    return {
      ok: false,
      error: `amount must be an integer in 0..=${MAX_ORDER_TOTAL}`,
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
export function validate_gift_card_expiry(
  expires_at_unix: number,
  now_unix: number
): Result<boolean, string> {
  if (expires_at_unix <= now_unix) {
    return { ok: false, error: "gift card expired" };
  }
  return { ok: true, value: true };
}

// Ticket 19 — Store Credit Wallet
export function apply_store_credit(
  total: OrderTotal,
  credit_balance: Money
): CreditSplit {
  assertIntInRange("total", total, 0, MAX_ORDER_TOTAL);
  assertIntInRange("credit_balance", credit_balance, 0, MAX_MONEY);
  const credit_used = Math.min(total, credit_balance);
  const remaining_due = total - credit_used;
  const credit_after = credit_balance - credit_used;
  return { credit_used, remaining_due, credit_after };
}

// Ticket 20 — Tiered Bulk Quantity Discount
export function bulk_discount_pct(qty: Qty): Pct {
  assertIntInRange("qty", qty, MIN_QTY, MAX_QTY);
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
export function net_return_refund(
  item_paid: OrderTotal,
  is_defective: boolean
): ReturnCalc {
  assertIntInRange("item_paid", item_paid, 0, MAX_ORDER_TOTAL);
  if (is_defective) {
    return { restock_fee: 0, refund_to_customer: item_paid };
  }
  const restock_fee = Math.floor((item_paid * 15) / 100);
  const refund_to_customer = item_paid - restock_fee;
  return { restock_fee, refund_to_customer };
}

// Ticket 22 — Promotional Cap on Stacked Savings
export function capped_checkout_discount(
  subtotal: Money,
  raw_discount: Money,
  max_discount_pct: Pct
): Money {
  assertIntInRange("subtotal", subtotal, 0, MAX_MONEY);
  assertIntInRange("raw_discount", raw_discount, 0, MAX_MONEY);
  assertIntInRange("max_discount_pct", max_discount_pct, 0, MAX_PCT);
  const pct_cap = Math.floor((subtotal * max_discount_pct) / 100);
  return Math.min(raw_discount, pct_cap);
}

// Ticket 23 — Single-Use Coupon Ledger (with Frame Preservation)
export function redeem_coupon_once(
  used: Record<string, number>,
  code: string,
  order_id: number
): Result<Record<string, number>, string> {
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
export function split_payment_three_way(
  total: OrderTotal,
  credit_balance: Money,
  gift_balance: Money
): ThreeWaySplit {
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
