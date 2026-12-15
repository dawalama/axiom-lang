#!/usr/bin/env python3
"""
Reproducible T19-24 behavioral mutant runner (M13-M18) for the
24-Ticket Checkout Evolution benchmark (Axiom Full vs. Axiom Ablation).
"""

import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
AXIOM_FULL = ROOT / "benchmarks/checkout-evolution/axiom/checkout_v24.ax"
AXIOM_ABL = ROOT / "benchmarks/checkout-evolution/axiom_ablation/checkout_v24.ax"
AXIOMC = ROOT / "target/debug/axiomc"

MUTANTS = [
    {
        "id": "M13_store_credit_zero_drain",
        "desc": "apply_store_credit leaves credit unused when total <= credit_balance",
        "old": "        return CreditSplit {\n            credit_used: total,\n            remaining_due: 0,\n            credit_after: credit_balance - total,\n        };",
        "new": "        return CreditSplit {\n            credit_used: 0,\n            remaining_due: total,\n            credit_after: credit_balance,\n        };",
    },
    {
        "id": "M14_bulk_tier_20_wrong_pct",
        "desc": "bulk_discount_pct returns 5% instead of 10% for qty >= 20",
        "old": "    } else if (qty >= 20) {\n        return 10;",
        "new": "    } else if (qty >= 20) {\n        return 5;",
    },
    {
        "id": "M15_restocking_fee_on_defective",
        "desc": "net_return_refund charges 15% restocking fee on defective items",
        "old": "    if (is_defective) {\n        return ReturnCalc {\n            restock_fee: 0,\n            refund_to_customer: item_paid,\n        };",
        "new": "    if (is_defective) {\n        let fee: OrderTotal = (item_paid * 15) / 100;\n        return ReturnCalc {\n            restock_fee: fee,\n            refund_to_customer: item_paid - fee,\n        };",
    },
    {
        "id": "M16_uncapped_checkout_discount",
        "desc": "capped_checkout_discount ignores max_discount_pct cap",
        "old": "    if (raw_discount <= pct_cap) {\n        return raw_discount;\n    } else {\n        return pct_cap;\n    }",
        "new": "    return raw_discount;",
    },
    {
        "id": "M17_coupon_ledger_frame_corruption",
        "desc": "redeem_coupon_once corrupts existing coupon entry while inserting new code",
        "old": "    let updated: Map[Str, U64] = map_insert(used, code, order_id);",
        "new": '    let tampered: Map[Str, U64] = map_insert(used, "WELCOME10", 0);\n    let updated: Map[Str, U64] = map_insert(tampered, code, order_id);',
    },
    {
        "id": "M18_three_way_split_wrong_order",
        "desc": "split_payment_three_way drains gift card before store credit",
        "old": "    let credit_split: CreditSplit = apply_store_credit(total, credit_balance);\n    let gift_split: PaymentSplit = apply_gift_card(credit_split.remaining_due, gift_balance);",
        "new": "    let gift_split: PaymentSplit = apply_gift_card(total, gift_balance);\n    let credit_split: CreditSplit = apply_store_credit(gift_split.card_charge, credit_balance);",
    },
]


def check_mutant(path: Path, extra_args: list[str], old: str, new: str) -> bool:
    orig = path.read_text()
    assert old in orig, f"Target not found in {path}: {old!r}"
    try:
        path.write_text(orig.replace(old, new, 1))
        res = subprocess.run(
            [str(AXIOMC), "check", str(path), *extra_args],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        return res.returncode != 0
    finally:
        path.write_text(orig)


def main():
    totals = {"axiom_full": 0, "axiom_ablation": 0}
    for m in MUTANTS:
        full_caught = check_mutant(AXIOM_FULL, ["--profile=verified-release", "--format=json"], m["old"], m["new"])
        abl_caught = check_mutant(AXIOM_ABL, ["--no-proofs", "--format=json"], m["old"], m["new"])
        totals["axiom_full"] += int(full_caught)
        totals["axiom_ablation"] += int(abl_caught)
        print(
            f"{m['id']:36s} | "
            f"Axiom Full: {'CAUGHT' if full_caught else 'ESCAPED':7s} | "
            f"Axiom Ablation (--no-proofs): {'CAUGHT' if abl_caught else 'ESCAPED':7s}"
        )
    print("\nSUMMARY (6 T19-24 mutants M13-M18):")
    print(json.dumps(totals, indent=2))


if __name__ == "__main__":
    main()
