"""Model inference only. Never execute generated code in this process."""

import json
import subprocess
import tempfile
import urllib.request


HOST = "http://127.0.0.1:11434/api/"


def request(path, payload=None):
    data = json.dumps(payload).encode() if payload else None
    with urllib.request.urlopen(HOST + path, data, timeout=300) as response:
        return json.load(response)


def ollama(folder, model, message, seed):
    payload = dict(
        model=model,
        messages=[dict(role="user", content=message)],
        stream=False,
        think=False,
        options=dict(seed=seed, temperature=0.7, num_ctx=16384, num_predict=4096),
    )
    (folder / "request.json").write_text(json.dumps(payload, indent=2))
    response = request("chat", payload)
    if not response.get("done") or not all(
        type(response.get(k)) is int and response[k] > 0
        for k in ("prompt_eval_count", "eval_count")
    ):
        raise ValueError("Incomplete inference or missing token usage")
    source = response["message"]["content"].strip()
    (folder / "response.json").write_text(json.dumps(response, indent=2))
    return source, dict(
        input=response["prompt_eval_count"],
        output=response["eval_count"],
        cached=None,
        reason=response.get("done_reason"),
    )


def parse_grok(stdout):
    data = json.loads(stdout)
    if (
        data.get("is_error") is not False
        or data.get("subtype") != "success"
        or data.get("stopReason") != "end_turn"
        or data.get("num_turns", 1) != 1
    ):
        raise ValueError(data.get("subtype") or "Grok run failed")
    text = (data.get("text") or data.get("result") or "").strip()
    if not text:
        raise ValueError("Empty Grok response")
    usage = data.get("usage") or {}
    cached = usage.get("cache_read_input_tokens") or 0
    prompt_tokens = usage.get("input_tokens") or 0
    output_tokens = usage.get("output_tokens") or 0
    if (
        any(type(v) is not int or v < 0 for v in (prompt_tokens, output_tokens, cached))
        or output_tokens == 0
        or prompt_tokens + cached == 0
        or usage.get("total_tokens", prompt_tokens + cached + output_tokens)
        != prompt_tokens + cached + output_tokens
    ):
        raise ValueError("Missing Grok token usage")
    return text, dict(
        input=prompt_tokens + cached,
        output=output_tokens,
        cached=cached,
        reason=data.get("stopReason"),
    )


def grok(folder, model, message):
    prompt_path = folder / "prompt.txt"
    if not prompt_path.exists():
        prompt_path.write_text(message)
    cmd = [
        "grok",
        "--prompt-file",
        str(prompt_path.resolve()),
        "--output-format",
        "json",
        "--max-turns",
        "1",
        "--no-memory",
        "--no-subagents",
        "--no-plan",
        "--disable-web-search",
        "--reasoning-effort",
        "low",
        "-m",
        model,
        "--disallowed-tools",
        "run_terminal_cmd,read_file,grep,list_dir,search_replace,write,web_search,web_fetch,spawn_subagent",
    ]
    with tempfile.TemporaryDirectory() as work:
        result = subprocess.run(
            cmd,
            cwd=work,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=900,
        )
    (folder / "stderr.txt").write_text(result.stderr)
    (folder / "events.jsonl").write_text(result.stdout)
    if result.returncode:
        raise subprocess.CalledProcessError(
            result.returncode, cmd, result.stdout, result.stderr
        )
    return parse_grok(result.stdout)
