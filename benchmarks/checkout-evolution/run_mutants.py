#!/usr/bin/env python3
"""
Reproducible full 18-mutant runner (M1-M18) for the 24-Ticket Checkout Evolution
benchmark (Axiom Full verified-release + T19-24 Axiom Ablation --no-proofs).
"""

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "benchmarks"))
from baseline_mutants import run_baselines
from axiom_mutants import check_mutant, require_clean

AXIOM_FULL = ROOT / "benchmarks/checkout-evolution/axiom/checkout_v24.ax"
AXIOM_ABL = ROOT / "benchmarks/checkout-evolution/axiom_ablation/checkout_v24.ax"
AXIOMC = ROOT / "target/debug/axiomc"

MUTANTS = [
    # T1-12 mutants (M1-M6)
    {
        "id": "M1_reversed_discount_stacking",
        "desc": "apply_stacked_discounts applies coupon before percentage",
        "rust": ["apply_fixed_coupon(after_pct, self.coupon_cents)", "apply_pct_discount(apply_fixed_coupon(subtotal, self.coupon_cents), self.pct)"],
        "ts": ["apply_fixed_coupon(afterPct, spec.coupon_cents)", "apply_pct_discount(apply_fixed_coupon(subtotal, spec.coupon_cents), spec.pct)"],
        "ablation": False,
        "old": "    let pct_savings: U64 = (subtotal * pct) / 100;\n    let after_pct: Money = subtotal - pct_savings;\n    if (coupon_cents >= after_pct) {\n        return 0;\n    } else {\n        return after_pct - coupon_cents;\n    }",
        "new": "    let after_c: Money = apply_fixed_coupon(subtotal, coupon_cents);\n    return apply_pct_discount(after_c, pct);",
    },
    {
        "id": "M2_shipping_threshold_off_by_one",
        "desc": "shipping_cost uses > 5000 instead of >= 5000",
        "rust": ["discounted_subtotal >= FREE_SHIPPING_THRESHOLD_CENTS", "discounted_subtotal > FREE_SHIPPING_THRESHOLD_CENTS"],
        "ts": ["discounted_subtotal >= FREE_SHIPPING_THRESHOLD", "discounted_subtotal > FREE_SHIPPING_THRESHOLD"],
        "ablation": False,
        "old": "            if (discounted_subtotal >= 5000) {",
        "new": "            if (discounted_subtotal > 5000) {",
    },
    {
        "id": "M3_tax_includes_shipping",
        "desc": "assemble_quote taxes discounted + shipping instead of discounted",
        "rust": ["compute_tax(discounted, tax_bps)", "compute_tax(discounted + shipping, tax_bps)"],
        "ts": ["compute_tax(discounted, input.tax_bps)", "compute_tax(discounted + shipping, input.tax_bps)"],
        "ablation": False,
        "old": "    let tax: Money = compute_tax(discounted, tax_bps);",
        "new": "    let tax: Money = compute_tax(discounted + shipping, tax_bps);",
    },
    {
        "id": "M4_gift_card_overcharge",
        "desc": "apply_gift_card charges card even when gift_balance covers total",
        "rust": ["total.min(gift_balance)", "if gift_balance >= total { 0 } else { gift_balance }"],
        "ts": ["Math.min(total, gift_balance)", "gift_balance >= total ? 0 : gift_balance"],
        "ablation": False,
        "old": "        return PaymentSplit {\n            gift_used: total,\n            card_charge: 0,\n            gift_remaining: gift_balance - total,\n        };",
        "new": "        return PaymentSplit {\n            gift_used: 0,\n            card_charge: total,\n            gift_remaining: gift_balance,\n        };",
    },
    {
        "id": "M5_loyalty_redemption_uncapped",
        "desc": "redeem_points ignores the 50% order total cap",
        "rust": ["points.min(total / 2)", "points.min(total)"],
        "ts": ["Math.min(points, Math.floor(total / 2))", "Math.min(points, total)"],
        "ablation": False,
        "old": "    if (points <= max_redeem) {\n        return points;\n    } else {\n        return max_redeem;\n    }",
        "new": "    if (points <= total) { return points; } else { return total; }",
    },
    {
        "id": "M6_vip_tier_20000_wrong_pct",
        "desc": "vip_discount_pct returns 10% instead of 20% for subtotal >= 20000",
        "rust": ["        VIP_TIER_HIGH_PCT\n", "        VIP_TIER_MID_PCT\n"],
        "ts": ["return 20;", "return 10;"],
        "ablation": False,
        "old": "    if (subtotal >= 20000) {\n        return 20;",
        "new": "    if (subtotal >= 20000) {\n        return 10;",
    },
    # T13-18 mutants (M7-M12)
    {
        "id": "M7_jurisdiction_wrong_ca_rate",
        "desc": "jurisdiction_tax_bps returns 800 instead of 825 for US-CA",
        "rust": ["=> Ok(825)", "=> Ok(800)"],
        "ts": ["value: 825", "value: 800"],
        "ablation": False,
        "old": '    if (region_code == "US-CA") {\n        return Ok(825);',
        "new": '    if (region_code == "US-CA") {\n        return Ok(800);',
    },
    {
        "id": "M8_ordered_discounts_ignores_flag",
        "desc": "apply_discounts_ordered ignores coupon_first flag",
        "rust": ["if coupon_first {", "if false {"],
        "ts": ["if (!coupon_first) {", "if (true) {"],
        "ablation": False,
        "old": "    if (coupon_first) {\n        let after_coupon: Money = apply_fixed_coupon(subtotal, coupon_cents);\n        return apply_pct_discount(after_coupon, pct);\n    } else {\n        return apply_stacked_discounts(subtotal, pct, coupon_cents);\n    }",
        "new": "    return apply_stacked_discounts(subtotal, pct, coupon_cents);",
    },
    {
        "id": "M9_bogo_drops_half_off",
        "desc": "bogo_half_off_total charges full price without BOGO discount",
        "rust": ["unit_cents * qty - discounted_items * savings_per_item", "unit_cents * qty"],
        "ts": ["gross - discounted_items * savings_per_item", "gross"],
        "ablation": False,
        "old": "    return total - savings;",
        "new": "    return total;",
    },
    {
        "id": "M10_refund_alloc_gift_first",
        "desc": "allocate_refund refunds gift card before card",
        "rust": ["refund_amount.min(card_charge)", "if refund_amount <= card_charge { 0 } else { card_charge }"],
        "ts": ["Math.min(refund_amount, card_charge)", "refund_amount <= card_charge ? 0 : card_charge"],
        "ablation": False,
        "old": "    if (refund_amount <= card_charge) {\n        return RefundSplit {\n            to_card: refund_amount,\n            to_gift: 0,\n        };",
        "new": "    if (refund_amount <= card_charge) {\n        return RefundSplit {\n            to_card: 0,\n            to_gift: refund_amount,\n        };",
    },
    {
        "id": "M11_refund_ledger_frame_corruption",
        "desc": "record_refund_tx corrupts existing entry while inserting new refund_id",
        "rust": ["let mut updated = seen.clone();", "let mut updated = seen.clone();\n    updated.insert(\"old_tx\".to_string(), 0);"],
        "ts": ["...seen, [refund_id]", "...seen, old_tx: 0, [refund_id]"],
        "ablation": False,
        "old": "    let updated: Map[Str, U64] = map_insert(seen, refund_id, amount);",
        "new": '    let tampered: Map[Str, U64] = map_insert(seen, "old_tx", 0);\n    let updated: Map[Str, U64] = map_insert(tampered, refund_id, amount);',
    },
    {
        "id": "M12_gift_card_allows_expired_exact_now",
        "desc": "validate_gift_card_expiry uses < instead of <= (allows expired at exact boundary)",
        "rust": ["expires_at_unix <= now_unix", "expires_at_unix < now_unix"],
        "ts": ["expires_at_unix <= now_unix", "expires_at_unix < now_unix"],
        "ablation": False,
        "old": "    if (expires_at_unix <= now_unix) {",
        "new": "    if (expires_at_unix < now_unix) {",
    },
    # T19-24 mutants (M13-M18) — also tested against Axiom Ablation (--no-proofs)
    {
        "id": "M13_store_credit_zero_drain",
        "desc": "apply_store_credit leaves credit unused when total <= credit_balance",
        "rust": ["total.min(credit_balance)", "if total <= credit_balance { 0 } else { credit_balance }"],
        "ts": ["Math.min(total, credit_balance)", "total <= credit_balance ? 0 : credit_balance"],
        "ablation": True,
        "old": "        return CreditSplit {\n            credit_used: total,\n            remaining_due: 0,\n            credit_after: credit_balance - total,\n        };",
        "new": "        return CreditSplit {\n            credit_used: 0,\n            remaining_due: total,\n            credit_after: credit_balance,\n        };",
    },
    {
        "id": "M14_bulk_tier_20_wrong_pct",
        "desc": "bulk_discount_pct returns 5% instead of 10% for qty >= 20",
        "rust": ["qty >= 20 {\n        10", "qty >= 20 {\n        5"],
        "ts": ["qty >= 20) {\n    return 10;", "qty >= 20) {\n    return 5;"],
        "ablation": True,
        "old": "    } else if (qty >= 20) {\n        return 10;",
        "new": "    } else if (qty >= 20) {\n        return 5;",
    },
    {
        "id": "M15_restocking_fee_on_defective",
        "desc": "net_return_refund charges 15% restocking fee on defective items",
        "rust": ["if is_defective {", "if false {"],
        "ts": ["if (is_defective) {", "if (false) {"],
        "ablation": True,
        "old": "    if (is_defective) {\n        return ReturnCalc {\n            restock_fee: 0,\n            refund_to_customer: item_paid,\n        };",
        "new": "    if (is_defective) {\n        let fee: OrderTotal = (item_paid * 15) / 100;\n        return ReturnCalc {\n            restock_fee: fee,\n            refund_to_customer: item_paid - fee,\n        };",
    },
    {
        "id": "M16_uncapped_checkout_discount",
        "desc": "capped_checkout_discount ignores max_discount_pct cap",
        "rust": ["raw_discount.min(pct_cap)", "raw_discount"],
        "ts": ["Math.min(raw_discount, pct_cap)", "raw_discount"],
        "ablation": True,
        "old": "    if (raw_discount <= pct_cap) {\n        return raw_discount;\n    } else {\n        return pct_cap;\n    }",
        "new": "    return raw_discount;",
    },
    {
        "id": "M17_coupon_ledger_frame_corruption",
        "desc": "redeem_coupon_once corrupts existing coupon entry while inserting new code",
        "rust": ["let mut updated = used.clone();", "let mut updated = used.clone();\n    updated.insert(\"WELCOME10\".to_string(), 0);"],
        "ts": ["...used, [code]", "...used, WELCOME10: 0, [code]"],
        "ablation": True,
        "old": "    let updated: Map[Str, U64] = map_insert(used, code, order_id);",
        "new": '    let tampered: Map[Str, U64] = map_insert(used, "WELCOME10", 0);\n    let updated: Map[Str, U64] = map_insert(tampered, code, order_id);',
    },
    {
        "id": "M18_three_way_split_wrong_order",
        "desc": "split_payment_three_way drains gift card before store credit",
        "rust": ["let credit = apply_store_credit(total, credit_balance);\n    let gift = apply_gift_card(credit.remaining_due, gift_balance);", "let gift = apply_gift_card(total, gift_balance);\n    let credit = apply_store_credit(gift.card_charge, credit_balance);"],
        "ts": ["const creditSplit = apply_store_credit(total, credit_balance);\n  const giftSplit = apply_gift_card(creditSplit.remaining_due, gift_balance);", "const giftSplit = apply_gift_card(total, gift_balance);\n  const creditSplit = apply_store_credit(giftSplit.card_charge, credit_balance);"],
        "ablation": True,
        "old": "    let credit_split: CreditSplit = apply_store_credit(total, credit_balance);\n    let gift_split: PaymentSplit = apply_gift_card(credit_split.remaining_due, gift_balance);",
        "new": "    let gift_split: PaymentSplit = apply_gift_card(total, gift_balance);\n    let credit_split: CreditSplit = apply_store_credit(gift_split.card_charge, credit_balance);",
    },
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baselines", action="store_true", help="Also run Rust and TypeScript")
    args = parser.parse_args()
    require_clean(AXIOMC, AXIOM_FULL)
    require_clean(AXIOMC, AXIOM_ABL, proofs=False)
    totals = {"axiom_full_18": 0, "axiom_ablation_t19_24": 0}
    if args.baselines:
        results = run_baselines(AXIOM_FULL.parents[1], "checkout", MUTANTS)
        for lang in ("rust", "ts"):
            totals[lang + "_unit"] = sum(row[lang] for row in results.values())
            print(lang, "missed:", [key for key, row in results.items() if not row[lang]])
    for m in MUTANTS:
        full_caught = check_mutant(AXIOMC, AXIOM_FULL, m["old"], m["new"])
        totals["axiom_full_18"] += int(full_caught)
        abl_str = "N/A"
        if m["ablation"]:
            abl_caught = check_mutant(AXIOMC, AXIOM_ABL, m["old"], m["new"], proofs=False)
            totals["axiom_ablation_t19_24"] += int(abl_caught)
            abl_str = "CAUGHT" if abl_caught else "ESCAPED"
        print(
            f"{m['id']:38s} | "
            f"Axiom Full: {'CAUGHT' if full_caught else 'ESCAPED':7s} | "
            f"Axiom Ablation (--no-proofs): {abl_str}"
        )
    print("\nSUMMARY (18 checkout mutants M1-M18):")
    print(json.dumps(totals, indent=2))


if __name__ == "__main__":
    main()
