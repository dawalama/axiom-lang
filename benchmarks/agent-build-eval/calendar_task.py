"""Gregorian operations with cumulative contracts and a standard-library oracle."""

from calendar import monthrange
from datetime import date

API = {
    "python": "def calculate(op: int, year: int, month: int, day: int) -> int",
    "typescript": "export function calculate(op:number, year:number, month:number, day:number): number",
    "rust": "pub fn calculate(op:u64, year:u64, month:u64, day:u64) -> u64",
    "axiom": "pub fn calculate(op: U64, year: U64, month: U64, day: U64) -> U64",
}
STAGES = [
    """Implement a pure proleptic Gregorian calendar without date or calendar libraries.
Inputs are nonnegative integers. Year is 1..9999, month 0..13 and day 0..32.
Only the operations specified so far are sent. Op 1 ignores day and returns
the number of days in the month or zero for a month outside 1..12. Leap years
are divisible by 4 except centuries unless divisible by 400.
calculate(1,1900,2,0) = 28 and calculate(1,2000,2,32) = 29.""",
    """Op 2 returns 1 for a valid date, 0 otherwise. Days begin at 1.
calculate(2,2024,2,29) = 1 and calculate(2,2023,4,31) = 0.""",
    """Op 3 returns the day of the year starting at 1 for January 1,
or 0 for an invalid date. calculate(3,2024,3,1) = 61 and calculate(3,2023,2,29) = 0.""",
]
PUBLIC = [
    [(1, 1900, 2, 0), (1, 2000, 2, 32)],
    [(2, 2024, 2, 29), (2, 2023, 4, 31)],
    [(3, 2024, 3, 1), (3, 2023, 2, 29)],
]
MONTHS = (31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31)
LEAP = "(year % 400 == 0 or (year % 4 == 0 and year % 100 != 0))"


def public_rules(stage):
    return "Keep each earlier operation unchanged. Use integer arithmetic only."


def prefix(stage):
    """Leave future operations unconstrained. Each clause covers one month."""
    if stage not in (1, 2, 3):
        raise ValueError(stage)
    clauses = [
        API["axiom"],
        "    requires (year >= 1 and year <= 9999 and month <= 13 and day <= 32)",
    ]
    for op in range(1, stage + 1):
        clauses.append(
            f"    ensures (op != {op} or (month >= 1 and month <= 12) or result == 0)"
        )
        for m, length in enumerate(MONTHS, 1):
            days = f"(if {LEAP} {{ 29 }} else {{ 28 }})" if m == 2 else str(length)
            if op == 1:
                value = days
            else:
                before = sum(MONTHS[: m - 1])
                offset = (
                    f"(if {LEAP} {{ {before+1} }} else {{ {before} }})"
                    if m > 2
                    else str(before)
                )
                valid = "1" if op == 2 else f"day + {offset}"
                value = f"(if (day >= 1 and day <= {days}) {{ {valid} }} else {{ 0 }})"
            clauses.append(
                f"    ensures (op != {op} or month != {m} or result == {value})"
            )
    return "\n".join(clauses) + "\n{\n"


def oracle(op, year, month, day):
    if op == 1:
        return monthrange(year, month)[1] if 1 <= month <= 12 else 0
    try:
        current = date(year, month, day)
    except ValueError:
        return 0
    return 1 if op == 2 else (current - date(year, 1, 1)).days + 1


def cases(stage):
    result = []
    for op in range(1, stage + 1):
        public = PUBLIC[op - 1]
        result.extend(("public", row, oracle(*row)) for row in public)
        for year in (
            1,
            4,
            100,
            400,
            1582,
            1600,
            1700,
            1800,
            1900,
            1999,
            2000,
            2023,
            2024,
            2100,
            2400,
            9999,
        ):
            for month in range(14):
                for day in (0, 15, 32) if op == 1 else range(33):
                    row = (op, year, month, day)
                    if row not in public:
                        result.append((str(op), row, oracle(*row)))
    return result
