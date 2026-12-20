"""Public inventory requirements, independent of the executable ledger oracle."""

API = {
    "axiom": """struct State { stock: U64, left: U64, right: U64, accepted: Bool }
pub fn step(stock: U64, left: U64, right: U64, event: U64, slot: U64, qty: U64) -> State""",
    "rust": """pub struct State { pub stock:u64, pub left:u64, pub right:u64, pub accepted:bool }
pub fn step(stock:u64, left:u64, right:u64, event:u64, slot:u64, qty:u64) -> State""",
    "python": "def step(stock:int, left:int, right:int, event:int, slot:int, qty:int) -> dict  # return stock, left, right, accepted",
    "typescript": "export function step(stock:number, left:number, right:number, event:number, slot:number, qty:number): {stock:number, left:number, right:number, accepted:boolean}",
}

STAGES = [
    """Implement a pure two-order warehouse. Integers only. Available stock plus
the reserved quantities left and right totals at most 8. Each order holds at
most 5. Inputs satisfy these limits and are nonnegative. Only introduced events
are sent. Slot is 0..3 and qty is 0..9. Accept only positive quantities and
valid slots. Slot 1 selects left and 2 selects right. Event 1 reserves qty
from stock for that order. Event 2 cancels qty back to stock. Partial moves
are allowed only when the entire requested qty can move. Reject overdrafts,
capacity violations and invalid requests atomically. Return all three updated
balances and accepted=true on success, unchanged balances and accepted=false
otherwise. step(5,1,2,1,1,3) returns (2,4,2,true).""",
    """Event 3 ships qty from the selected reservation, reducing warehouse total
without changing available stock. Event 4 receives qty into stock from outside,
only with slot 0. Respect warehouse capacity. step(3,2,1,4,0,3) returns (3,2,1,false).""",
    """Event 5 transfers qty from the selected reservation to the other order,
without touching stock. Event 6 replaces the selected reservation with exactly
qty, drawing the difference from stock or refunding it. Reject unchanged
targets. All earlier limits still apply. step(1,4,3,6,1,5) returns (0,5,3,true).""",
]


def public_rules(stage):
    return "\n".join(
        [
            "1 stock to order, 2 order to stock. Preserve all untouched balances.",
            "3 order to outside, 4 outside to stock (slot 0 only).",
            "5 order to opposite order, 6 set selected order to a new positive total.",
        ][:stage]
    )


def prefix(stage):
    if stage not in (1, 2, 3):
        raise ValueError(stage)
    lines = [
        API["axiom"],
        "    requires (stock <= 8 and left <= 5 and right <= 5)",
        "    requires (stock + left + right <= 8 and slot <= 3 and qty <= 9)",
    ]
    for event in range(1, 2 * stage + 1):
        valid = []
        # Receiving uses the warehouse slot. Other requests select one order.
        slots = (
            [(0, "left", "right")]
            if event == 4
            else [(1, "left", "right"), (2, "right", "left")]
        )
        for slot, order, other in slots:
            test, stock_after, order_after, other_after = {
                1: (
                    f"qty <= stock and {order} + qty <= 5",
                    "stock - qty",
                    f"{order} + qty",
                    other,
                ),
                2: (f"qty <= {order}", "stock + qty", f"{order} - qty", other),
                3: (f"qty <= {order}", "stock", f"{order} - qty", other),
                4: ("stock + left + right + qty <= 8", "stock + qty", order, other),
                5: (
                    f"qty <= {order} and {other} + qty <= 5",
                    "stock",
                    f"{order} - qty",
                    f"{other} + qty",
                ),
                6: (
                    f"qty != {order} and qty <= 5 and qty <= stock + {order}",
                    f"stock + {order} - qty",
                    "qty",
                    other,
                ),
            }[event]
            guard = f"slot == {slot} and qty > 0 and {test}"
            valid.append(f"({guard})")
            lines.append(
                f"    ensures (not (event == {event} and {guard}) or "
                f"(result.accepted and result.stock == {stock_after} "
                f"and result.{order} == {order_after} and result.{other} == {other_after}))"
            )
        lines.append(
            f"    ensures (not (event == {event} and not ({' or '.join(valid)})) or "
            "(not result.accepted and result.stock == stock and result.left == left and result.right == right))"
        )
    return "\n".join(lines) + "\n{\n"
