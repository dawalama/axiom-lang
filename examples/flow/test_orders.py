"""Independent scenario and boundary checks for the order playground."""

from unittest import TestCase
from unittest.mock import patch
from app import dispatch


def experiment(*commands, variant="original"):
    return dispatch(
        None,
        dict(
            op="order",
            total=100,
            variant=variant,
            events=[dict(event=e, amount=a, expected=v) for e, a, v in commands],
        ),
    )


class Orders(TestCase):
    def test_transition_table(self):
        # A valid path to each phase and the only permitted outgoing events.
        paths = {
            "Open": ([], {"Reserve": "Reserved", "Cancel": "Cancelled"}),
            "Reserved": (["Reserve"], {"Capture": "Paid", "Cancel": "Cancelled"}),
            "Paid": (["Reserve", "Capture"], {"Ship": "Shipped"}),
            "Shipped": (["Reserve", "Capture", "Ship"], {"Refund": "Shipped"}),
            "Cancelled": (["Cancel"], {}),
        }
        for phase, (prefix, allowed) in paths.items():
            before = [(e, 0, i) for i, e in enumerate(prefix)]
            for event in ("Reserve", "Capture", "Ship", "Cancel", "Refund"):
                step = (event, 30 if event == "Refund" else 0, len(prefix))
                states = experiment(*before, step, step)["states"]
                self.assertEqual(states[-3]["phase"], phase)
                self.assertEqual(
                    states[-2],
                    dict(
                        phase=allowed.get(event, phase),
                        revision=len(prefix) + int(event in allowed),
                        refunded=30 if event == "Refund" and event in allowed else 0,
                    ),
                )
                self.assertEqual(states[-1], states[-2])

    def test_edit_proof_is_isolated(self):
        path = [
            ("Reserve", 0, 0),
            ("Capture", 0, 1),
            ("Ship", 0, 2),
            ("Refund", 70, 3),
            ("Refund", 50, 4),
            ("Refund", 30, 4),
        ]
        clean = experiment(*path)
        changed = experiment(*path, variant="strict")
        self.assertEqual(clean["states"], changed["states"])
        self.assertEqual([s["refunded"] for s in clean["states"][-3:]], [70, 70, 100])
        self.assertEqual(clean["proof"]["status"], "verified")
        self.assertEqual(changed["proof"]["status"], "rejected")
        witness = changed["proof"]["witness"]
        self.assertEqual(
            int(witness["captured"]) - int(witness["used"]), int(witness["amount"])
        )

    def test_invalid_inputs_and_missing_verification(self):
        for event in (
            ("Invalidate", 0, 0),
            ("Reserve", 1, 0),
            ("Refund", False, 0),
            ("Refund", 1, -1),
        ):
            with self.assertRaises(ValueError):
                experiment(event)
        with self.assertRaises(ValueError):
            experiment(variant="custom")
        for mode in ("original", "strict"):
            with patch(
                "orders.compiler",
                return_value={
                    "status": "ok",
                    "diagnostics": [],
                    "verification": {"unknown": 1, "proved": 1, "failed": 0},
                },
            ):
                with self.assertRaises(ValueError):
                    experiment(variant=mode)
