"""Single-model OpenRouter generation with a shared, persistent spending limit."""

import os
from decimal import Decimal
from pathlib import Path

from quota import Limited
from tinfoil_worker import parse_completion, Truncated


def complete(model, prompt, ledger, budget):
    import fcntl
    import httpx
    from dotenv import dotenv_values

    key = os.getenv("OPENROUTER_API_KEY") or dotenv_values(
        Path(__file__).resolve().parents[2] / ".env", interpolate=False
    ).get("OPENROUTER_API_KEY")
    if not key:
        raise RuntimeError("Missing OPENROUTER_API_KEY")
    ledger.parent.mkdir(parents=True, exist_ok=True)
    with ledger.with_name(ledger.name + ".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        spent = Decimal(ledger.read_text()) if ledger.exists() else Decimal(0)
        reserved = reserve(ledger, spent, budget, prompt)
        response = httpx.post(
            "https://openrouter.ai/api/v1/chat/completions",
            headers={"Authorization": "Bearer " + key},
            json=dict(
                model=model,
                messages=[dict(role="user", content=prompt)],
                reasoning={"effort": "high", "exclude": True},
                max_tokens=16384,
                provider={
                    "allow_fallbacks": False,
                    "require_parameters": True,
                    "max_price": {"prompt": 4, "completion": 20, "request": 0},
                },
            ),
            timeout=600,
        )
        if response.status_code == 429:
            record(ledger, spent)
            raise Limited(response.headers.get("retry-after"))
        if response.status_code != 200:
            raise RuntimeError(
                f"OpenRouter HTTP {response.status_code}. Reservation retained."
            )
        data = response.json()
        cost = Decimal(str(data["usage"]["cost"]))
        if not cost.is_finite() or cost < 0:
            raise ValueError("Invalid provider cost")
        record(ledger, spent + cost)
        if cost > reserved:
            raise ValueError("OpenRouter cost exceeded reservation")
        try:
            body, usage = parse_completion(data, model)
        except Truncated as exc:
            exc.usage.update(cost_usd=str(cost), max_tokens=16384)
            raise
        return body, dict(usage, cost_usd=str(cost), max_tokens=16384)


def record(path, amount):
    temp = path.with_name(path.name + ".tmp")
    temp.write_text(str(amount))
    temp.replace(path)


def reserve(path, spent, budget, prompt):
    # Reserve every possible completion token plus a conservative UTF-8 input estimate.
    cost = Decimal(16384 * 20 + (len(prompt.encode()) + 1024) * 8) / 1_000_000
    if not budget.is_finite() or spent < 0 or spent + cost > budget:
        raise ValueError("Insufficient remaining OpenRouter budget")
    record(path, spent + cost)
    return cost
