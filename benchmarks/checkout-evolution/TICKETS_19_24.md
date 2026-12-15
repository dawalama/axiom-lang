# Symmetrical Sequential Evolution Study — Tickets 19 through 24

Extend your existing Tickets 1–18 Checkout & Loyalty Cart Engine **strictly one ticket at a time** (19 -> 20 -> 21 -> 22 -> 23 -> 24), running your verification/test gate after **every single ticket** while preserving 100% of Tickets 1–18.

---

## Ticket 19 — Store Credit Wallet
`apply_store_credit(total: OrderTotal, credit_balance: Money) -> CreditSplit`
- Struct/object `CreditSplit { credit_used, remaining_due, credit_after }`
- `credit_used = min(total, credit_balance)`
- `remaining_due = total - credit_used`
- `credit_after = credit_balance - credit_used`
- Conservation: `credit_used + remaining_due == total` and `credit_used + credit_after == credit_balance`.

## Ticket 20 — Tiered Bulk Quantity Discount
`bulk_discount_pct(qty: Qty) -> Pct`
- `15` if `qty >= 100`
- `10` if `qty >= 20`
- `5` if `qty >= 5`
- `0` otherwise

## Ticket 21 — Restocking Fee on Non-Defective Returns
`net_return_refund(item_paid: OrderTotal, is_defective: Bool) -> ReturnCalc`
- Struct/object `ReturnCalc { restock_fee, refund_to_customer }`
- If `is_defective == true`: `restock_fee = 0`, `refund_to_customer = item_paid`.
- If `is_defective == false`: `restock_fee = (item_paid * 15) / 100` (floor), `refund_to_customer = item_paid - restock_fee`.
- Conservation: `restock_fee + refund_to_customer == item_paid`.

## Ticket 22 — Promotional Cap on Stacked Savings
`capped_checkout_discount(subtotal: Money, raw_discount: Money, max_discount_pct: Pct) -> Money`
- Computes `pct_cap = (subtotal * max_discount_pct) / 100` (floor).
- Returns `min(raw_discount, pct_cap)`.
- Invariants: `result <= raw_discount`, `result <= pct_cap`, `result <= subtotal`.

## Ticket 23 — Single-Use Coupon Ledger (with Frame Preservation)
`redeem_coupon_once(used: Map[Str, U64], code: Str, order_id: U64) -> Result[Map[Str, U64], Str]`
- If `code` already exists in `used`, return `Err("coupon already redeemed")`.
- Otherwise return `Ok(updated)` with `code -> order_id` inserted and **all existing entries unchanged**.
- (In TypeScript: `Record<string, number>`, non-mutating; in Rust: `&BTreeMap<String, u64>`.)

## Ticket 24 — Three-Way Payment Split + Refactor
`split_payment_three_way(total: OrderTotal, credit_balance: Money, gift_balance: Money) -> ThreeWaySplit`
- Struct/object `ThreeWaySplit { credit_used, gift_used, card_charge, credit_after, gift_after }`
- Applies **store credit first**, then **gift card** on the remaining due, then **credit card** on whatever remains.
- Conservation:
  - `credit_used + gift_used + card_charge == total`
  - `credit_used + credit_after == credit_balance`
  - `gift_used + gift_after == gift_balance`
- Also verify 100% of Tickets 1–23 remain unbroken.
