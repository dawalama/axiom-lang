"""A trusted host supplies eligibility and a tie-aware preference relation."""


def choice_rule(count, winner, eligible, at_least_as_good):
    """Specify a one-based winner, with zero reserved for no eligible entry.

    Both callbacks operate on zero-based index expressions. The comparison
    must include the application's policy for ties, including self-comparison.
    """
    j = f"({winner} - 1)"
    return f"""({winner} == 0 or ({winner} <= {count} and ({eligible(j)}))) and
        (probe >= {count} or not ({eligible("probe")}) or
        ({winner} > 0 and {winner} <= {count} and ({at_least_as_good(j, "probe")})))"""
