# E-Commerce Checkout & Loyalty Cart Engine — 12-Ticket Evolution Spec

This specification defines 12 sequential product tickets for an **E-Commerce Checkout & Loyalty Cart Engine**. All monetary values are integer **cents** (`0..=1_000_000_000`, i.e., up to $10,000,000.00). All divisions use integer floor division.

Implement all 12 tickets with the exact function names, field names, and semantics below.

---

## Domain Bounds
- `Money`: integer in `0..=1_000_000_000` (cents)
- `Qty`: integer in `1..=10_000`
- `Pct`: integer in `0..=100` (percentage)
- `TaxBps`: integer in `0..=2_500` (basis points, 0% to 25%, where `10_000` = 100%)
- `Sku`: UTF-8 string with byte length `1..=64`

---

## Ticket 1 — Line Item Subtotal
`line_total(unit_cents, qty) -> integer`
- Inputs: `unit_cents: Money`, `qty: Qty`
- Note: `unit_cents <= 100_000_000` (or `unit_cents * qty <= 1_000_000_000`) so the line total fits in `Money`. Specifically, enforce `unit_cents <= 100_000` OR `unit_cents * qty <= 1_000_000_000`.
- Returns `unit_cents * qty`.

## Ticket 2 — Percentage Discount
`apply_pct_discount(subtotal, pct) -> integer`
- Inputs: `subtotal: Money`, `pct: Pct`
- Discount amount is `(subtotal * pct) / 100` (floor).
- Returns `subtotal - (subtotal * pct) / 100`.

## Ticket 3 — Fixed-Amount Coupon
`apply_fixed_coupon(subtotal, coupon_cents) -> integer`
- Inputs: `subtotal: Money`, `coupon_cents: Money`
- If `coupon_cents >= subtotal`, returns `0`; otherwise returns `subtotal - coupon_cents`.
- Must never underflow below `0`.

## Ticket 4 — Stackable Discounts (Order of Operations)
`apply_stacked_discounts(subtotal, pct, coupon_cents) -> integer`
- Inputs: `subtotal: Money`, `pct: Pct`, `coupon_cents: Money`
- **Rule**: Apply the percentage discount FIRST (`after_pct = apply_pct_discount(subtotal, pct)`), then apply the fixed coupon (`apply_fixed_coupon(after_pct, coupon_cents)`).

## Ticket 5 — Tiered Shipping with Free-Shipping Threshold
`shipping_cost(discounted_subtotal, is_express) -> integer`
- Inputs: `discounted_subtotal: Money`, `is_express: Bool`
- **Rules**:
  - If `discounted_subtotal == 0`, shipping is `0` (even if `is_express` is true).
  - Else if `is_express` is true, shipping is `1999` ($19.99).
  - Else if `discounted_subtotal >= 5000` ($50.00), standard shipping is FREE (`0`).
  - Else standard shipping is `799` ($7.99).

## Ticket 6 — Sales Tax in Basis Points
`compute_tax(taxable_amount, tax_bps) -> integer`
- Inputs: `taxable_amount: Money`, `tax_bps: TaxBps`
- Returns `(taxable_amount * tax_bps) / 10_000` (floor).

## Ticket 7 — Full Checkout Quote
`checkout_quote(subtotal, pct, coupon_cents, tax_bps, is_express) -> Quote`
- Returns struct/object `Quote { discounted, shipping, tax, total }`:
  - `discounted = apply_stacked_discounts(subtotal, pct, coupon_cents)`
  - `shipping = shipping_cost(discounted, is_express)`
  - `tax = compute_tax(discounted, tax_bps)` *(tax applies to discounted merchandise only, NOT shipping)*
  - `total = discounted + shipping + tax`

## Ticket 8 — Gift Card Split Payment
`apply_gift_card(total, gift_balance) -> PaymentSplit`
- Inputs: `total: Money`, `gift_balance: Money`
- Returns struct/object `PaymentSplit { gift_used, card_charge, gift_remaining }`:
  - `gift_used = min(total, gift_balance)`
  - `card_charge = total - gift_used`
  - `gift_remaining = gift_balance - gift_used`
  - Conservation: `gift_used + card_charge == total` and `gift_used + gift_remaining == gift_balance`.

## Ticket 9 — Loyalty Points Earning & Redemption Cap
- `earn_points(card_charge) -> integer`: earns `card_charge / 100` points (1 point per full $1 charged to card).
- `redeem_points(total, points) -> integer`: each point is worth 1 cent, **capped at 50% of `total`** (`total / 2`, integer floor), and cannot exceed available `points`. Returns the discount in cents: `min(points, total / 2)`.

## Ticket 10 — Partial Refund with Cumulative Cap
`process_refund(paid_total, already_refunded, refund_request) -> Result[RefundOut, Str]`
- Inputs: `paid_total: Money`, `already_refunded: Money`, `refund_request: Money`
- Rejects with an error if:
  - `already_refunded > paid_total`
  - `refund_request == 0`
  - `refund_request > paid_total - already_refunded`
- Otherwise returns `Ok(RefundOut { new_refunded, remaining_refundable })` where:
  - `new_refunded = already_refunded + refund_request`
  - `remaining_refundable = paid_total - new_refunded`

## Ticket 11 — JSON Checkout Request Trust Boundary
Parse a JSON object representing a `CheckoutRequest`:
```json
{
  "sku": "TSHIRT-BLK-M",
  "unit_cents": 2500,
  "qty": 2,
  "pct": 10,
  "coupon_cents": 500,
  "tax_bps": 825,
  "is_express": false
}
```
- Must validate ALL domain bounds at ingress:
  - `sku`: string, UTF-8 byte length `1..=64`
  - `unit_cents`: integer in `0..=1_000_000_000` (must reject floats/fractions, negative numbers, > max)
  - `qty`: integer in `1..=10_000` (must reject 0, negative, floats, > 10_000)
  - `pct`: integer in `0..=100`
  - `coupon_cents`: integer in `0..=1_000_000_000`
  - `tax_bps`: integer in `0..=2_500`
  - `is_express`: boolean

## Ticket 12 — Transformative Refactor + VIP Tiered Discount
- Add `vip_discount_pct(subtotal) -> Pct`:
  - `20` if `subtotal >= 20_000` ($200+)
  - `10` if `subtotal >= 10_000` ($100–$199.99)
  - `5` otherwise
- Refactor `apply_stacked_discounts` and `checkout_quote` internals cleanly while preserving 100% of Tickets 1–11 behavior and contracts.
