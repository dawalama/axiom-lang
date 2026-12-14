// E-Commerce Checkout & Loyalty Cart Engine (Tickets 1–12)
// All monetary values are integer cents (0..=1_000_000_000).
// All divisions use integer floor division.

export const MAX_MONEY = 1_000_000_000;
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

export interface CheckoutRequest {
  sku: Sku;
  unit_cents: Money;
  qty: Qty;
  pct: Pct;
  coupon_cents: Money;
  tax_bps: TaxBps;
  is_express: boolean;
}

export type Result<T> =
  | { ok: true; value: T }
  | { ok: false; error: string };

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
