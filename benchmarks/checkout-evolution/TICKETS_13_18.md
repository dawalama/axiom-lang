# Sequential Evolution Study — Tickets 13 through 18

Extend your existing Tickets 1–12 Checkout & Loyalty Cart Engine sequentially through **6 new product tickets (Tickets 13–18)** while preserving **100% of Tickets 1–12 behavior and contracts**.

All monetary values are integer cents (`Money`: `0..=1_000_000_000`, `OrderTotal`: `0..=2_000_000_000`). All divisions use integer floor division.

---

## Ticket 13 — Jurisdiction-Specific Tax Policy
`jurisdiction_tax_bps(region_code: Str) -> Result[TaxBps, Str]`
- `"US-CA"` -> `Ok(825)`
- `"US-NY"` -> `Ok(888)`
- `"US-OR"` -> `Ok(0)`
- `"EU-DE"` -> `Ok(1900)`
- Any other string -> `Err("unsupported tax jurisdiction")`

## Ticket 14 — Configurable Discount Ordering
`apply_discounts_ordered(subtotal: Money, pct: Pct, coupon_cents: Money, coupon_first: Bool) -> Money`
- If `coupon_first == false`: apply percentage discount FIRST, then fixed coupon clamped at 0 (identical to `apply_stacked_discounts`).
- If `coupon_first == true`: apply fixed coupon FIRST (`after_coupon = apply_fixed_coupon(subtotal, coupon_cents)`), then apply percentage discount (`apply_pct_discount(after_coupon, pct)`).
- Must NOT break or change `apply_stacked_discounts` from Ticket 4.

## Ticket 15 — Buy-One-Get-One (BOGO) Half-Off Promotion
`bogo_half_off_total(unit_cents: Money, qty: Qty) -> Money`
- Precondition: `unit_cents * qty <= 1_000_000_000`.
- Every 2nd item is 50% off (floor):
  - `discounted_items = qty / 2`
  - `savings_per_item = unit_cents / 2`
  - Returns `unit_cents * qty - discounted_items * savings_per_item`.
- Invariants: `result <= unit_cents * qty` and `result >= (unit_cents * qty) / 2`.

## Ticket 16 — Proportional Refund Allocation (Card First, Then Gift Card)
`allocate_refund(refund_amount: OrderTotal, gift_used: OrderTotal, card_charge: OrderTotal) -> RefundSplit`
- Precondition: `refund_amount <= gift_used + card_charge` and `gift_used + card_charge <= 2_000_000_000`.
- Returns struct/object `RefundSplit { to_card, to_gift }`:
  - Refund is allocated to the credit card FIRST up to `card_charge`: `to_card = min(refund_amount, card_charge)`
  - Any remainder is returned to the gift card: `to_gift = refund_amount - to_card`
- Conservation invariants:
  - `to_card + to_gift == refund_amount`
  - `to_card <= card_charge`
  - `to_gift <= gift_used`

## Ticket 17 — Idempotent Refund Ledger
`record_refund_tx(seen: Map[Str, U64], refund_id: Str, amount: OrderTotal) -> Result[Map[Str, U64], Str]`
- If `refund_id` already exists in `seen`, return `Err("duplicate refund_id")`.
- Otherwise insert `refund_id -> amount` and return `Ok(updated_map)`.
- (In TypeScript, `seen` is `Record<string, number>` and returns a new object without mutating the input; in Rust, `BTreeMap<String, u64>`.)

## Ticket 18 — Gift Card Expiration Check
`validate_gift_card_expiry(expires_at_unix: I64, now_unix: I64) -> Result[Bool, Str]`
- If `expires_at_unix <= now_unix`, return `Err("gift card expired")`.
- Otherwise return `Ok(true)`.
