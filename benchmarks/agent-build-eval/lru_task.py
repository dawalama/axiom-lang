"""Public-only LRU code generation interface. No reference package or private tests."""

import json
import re
import textwrap

API = {
    "python": """def step(values: dict[str,int], order: list[str], capacity: int, op: int, key: str, value: int) -> dict:
""",
    "typescript": """export function step(values:Record<string,number>,order:string[],capacity:number,op:number,key:string,value:number): {values:Record<string,number>,order:string[],reply:number|null} {
""",
    "rust": """use std::collections::BTreeMap;
pub struct State { pub values:BTreeMap<String,u64>, pub order:Vec<String>, pub reply:Option<u64> }
pub fn step(values:BTreeMap<String,u64>,order:Vec<String>,capacity:u64,op:u64,key:String,value:u64) -> State {
""",
    "axiom": """struct State { values: Map[Str, U64], order: List[Str], reply: Option[U64] }
pub fn step(values: Map[Str, U64], order: List[Str], capacity: U64, op: U64, key: Str, value: U64) -> State
""",
}
RULES = [
    [
        "op != 1 or (is_none(result.reply) and map_get(result.values, key) == Some(value))",
        "op != 2 or (result.reply == map_get(values, key) and result.values == values)",
    ],
    [],
    [
        "op != 3 or (result.values == values and result.order == order and result.reply == map_get(values, key))",
        "op != 4 or (result.values == values and result.order == order and ((map_contains(values, key) and result.reply == Some(1)) or (not map_contains(values, key) and result.reply == Some(0))))",
    ],
    [
        "op != 5 or ((map_contains(values, key) and result.reply == Some(1)) or (not map_contains(values, key) and result.reply == Some(0)))",
        "op != 5 or not map_contains(result.values, key)",
        "op != 6 or (is_none(result.reply) and map_len(result.values) == 0 and list_len(result.order) == 0)",
    ],
]
TICKETS = [
    "1. Implement op 1 put new key (reply null) and op 2 get (reply stored value or null on miss). Puts and successful gets make that key newest. Misses change nothing. For now only new keys are inserted and space is available.",
    "2. Puts of new keys can now arrive at capacity. Remove the oldest key and its value to make room.",
    "3. Add op 3 peek like get, and op 4 has returning 1 if present else 0. Neither changes values or order.",
    "4. Put can now replace an existing key, even at capacity. Make it newest without evicting another. Add op 5 delete (remove key, reply 1 if present else 0), and op 6 clear (empty cache, reply null). Preserve relative order of untouched keys.",
]


def prefix(lang, stage):
    if lang != "axiom":
        return API[lang]
    return (
        API[lang]
        + "    requires (capacity >= 1 and capacity <= 5)\n"
        + "".join(f"    ensures ({p})\n" for rules in RULES[:stage] for p in rules)
        + "{\n"
    )


def patch(old, answer):
    answer = re.sub(r"^\s*```[^\n]*\n|\n```\s*$", "", answer)
    parts = re.split(r"(?m)^@@ (body|helpers)[ \t]*\r?$", answer)
    if parts[0].strip() or len(parts) < 3 or len(set(parts[1::2])) != len(parts[1::2]):
        raise ValueError(
            "Use exact @@ body and optional @@ helpers markers on their own lines, no fences or prose."
        )
    new = {
        **old,
        **{k: textwrap.dedent(v.strip("\n")) for k, v in zip(parts[1::2], parts[2::2])},
    }
    if not new.get("body", "").strip():
        raise ValueError("Supply nonempty @@ body")
    return new


def render(lang, stage, files):
    body = files["body"] + "\n"
    return (
        prefix(lang, stage)
        + (textwrap.indent(body, "    ") if lang == "python" else body + "}\n")
        + files.get("helpers", "")
        + "\n"
    )


def prompt(lang, stage, public, old, feedback, reference):
    return "\n\n".join(
        filter(
            None,
            [
                "Use no tools. Return only replacement source sections, no prose or Markdown. The runner supplies the declaration, opening and closing braces or Python indentation. Write @@ body on its own line then the complete statements inside step including return. Optional @@ helpers on its own line replaces a separate file of private top-level helper definitions appended after step. Omitted sections stay unchanged. No imports, external packages, unsafe, IO, globals, tests or main.",
                {
                    "axiom": "Axiom verified-release. Fixed contracts apply to arbitrary inputs satisfying requires. No extra preconditions. Null is None, present is Some(n).",
                    "rust": "Rust 2021. Inputs owned. Null is None, present is Some(n).",
                    "python": "Python 3. Null is None. Return a dict. Body starts at column one before automatic indentation.",
                    "typescript": "Strict TypeScript ES2020 CommonJS. Return an object.",
                }[lang],
                "Build a pure cache step returning values, order and reply. No input mutation. values maps arbitrary case-sensitive strings to integers 0..65535. order contains each stored key exactly once, oldest first. Initially empty. Capacity is fixed 1..5. Calls receive state from previous steps. Only introduced operations occur. Ignore unused arguments. Preserve earlier features.",
                *TICKETS[:stage],
                prefix(lang, stage),
                "Public examples as sequences of [capacity, [[op,key,value],...], replies, final oldest-first order].\n"
                + json.dumps(public, ensure_ascii=False),
                reference if lang == "axiom" else "",
                "Current sections:\n"
                + "\n".join("@@ " + k + "\n" + v for k, v in old.items())
                if old
                else "",
                "Repair using public feedback:\n" + feedback if feedback else "",
            ],
        )
    )
