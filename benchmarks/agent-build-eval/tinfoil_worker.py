"""Inference only. Never put provider keys in worker environments or artifacts."""

from pathlib import Path
import os
import time

from quota import Limited


class Truncated(ValueError):
    def __init__(self, usage):
        super().__init__("Completion token limit reached")
        self.usage = usage


def parse_completion(data, model):
    choices = data.get("choices")
    if data.get("model") != model or not isinstance(choices, list) or len(choices) != 1:
        raise ValueError("Unexpected model or choice count")
    choice = choices[0]
    u = data.get("usage") or {}
    counts = [u.get(k) for k in ("prompt_tokens", "completion_tokens", "total_tokens")]
    if (
        any(type(v) is not int or v <= 0 for v in counts)
        or sum(counts[:2]) != counts[2]
    ):
        raise ValueError("Missing or inconsistent token counts")
    if choice.get("finish_reason") == "length":
        raise Truncated(dict(model=model, input=counts[0], output=counts[1]))
    msg = choice.get("message") or {}
    body = msg.get("content")
    if (
        choice.get("finish_reason") != "stop"
        or msg.get("role") != "assistant"
        or msg.get("tool_calls")
        or msg.get("function_call")
        or msg.get("refusal")
        or not isinstance(body, str)
        or not body.strip()
    ):
        raise ValueError("Incomplete inference or tool request")
    return body, dict(model=model, input=counts[0], output=counts[1])


def complete(model, prompt, *, max_tokens=8192):
    from dotenv import dotenv_values
    from tinfoil import create_client

    key = os.getenv("TINFOIL_API_KEY") or dotenv_values(
        Path(__file__).resolve().parents[2] / ".env", interpolate=False
    ).get("TINFOIL_API_KEY")
    if not key:
        raise RuntimeError("Missing TINFOIL_API_KEY")
    start = time.monotonic()
    try:
        with create_client(
            api_key=key, timeout=max(480, max_tokens / 30), max_retries=0
        ) as client:
            response = client.chat.completions.create(
                model=model,
                messages=[dict(role="user", content=prompt)],
                max_tokens=max_tokens,
                temperature=0.2,
            )
    except Exception as exc:
        if getattr(exc, "status_code", None) == 429 and getattr(
            exc, "code", None
        ) not in ("insufficient_quota", "billing_hard_limit_reached"):
            headers = getattr(getattr(exc, "response", None), "headers", {})
            raise Limited(headers.get("retry-after")) from None
        raise RuntimeError(f"Tinfoil inference failed ({type(exc).__name__})") from None
    body, usage = parse_completion(response.model_dump(), model)
    usage["seconds"] = round(time.monotonic() - start, 2)
    return body, usage
