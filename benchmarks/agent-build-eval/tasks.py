"""Public requirements. Each stage adds behavior to the previous stages."""

from pathlib import Path

import cache_contract
import calendar_task
import inventory_contract
import resolver_task
import search_task
import session_contract

RULES = {
    "calendar": calendar_task,
    "inventory": inventory_contract,
    "sessions": session_contract,
    "cache": cache_contract,
}

ROOT = Path(__file__).resolve().parents[2]
REFERENCE = (ROOT / "docs/llms.txt").read_text()
LANGUAGES = {"python": "py", "typescript": "ts", "rust": "rs", "axiom": "ax"}
STAGES = {
    "calendar": calendar_task.STAGES,
    "search": search_task.STAGES,
    "resolver": resolver_task.STAGES,
    "inventory": inventory_contract.STAGES,
    "cache": cache_contract.STAGES,
    "money": [
        """Implement a pure integer money library. calculate(op, amount, operand, currency,
other, weights) returns a list of amounts. Money is in minor units. All scalar inputs
are integers from 0 to 10^12 inclusive. Amounts above 10^9 and currencies other than
1 or 2 are invalid. Return [] for any invalid operation, including any result outside
0..10^9. For op 1 add operand, for op 2 subtract operand. Both require operand to be
a valid amount and other to equal currency. For op 3 multiply by operand (0..10^6),
ignoring other. Return a singleton list on success. Ignore weights for these ops.
Only specified ops will be sent. Examples with empty weights:
calculate(1, 10, 5, 1, 1, []) = [15], calculate(2, 2, 3, 1, 1, []) = [].""",
        """Add op 4, proportional allocation. Ignore operand and other. Require exactly
two integer weights, each 0..10^9, with positive sum. Inputs may contain 0..16
weights, each 0..10^12. For each share floor the exact amount times its weight
divided by total weight. Distribute leftover units one each to positive-weight
recipients in original order. Return shares in order, including zeros.
calculate(4, 7, 0, 1, 0, [1, 2]) = [3, 4].""",
        """Add op 5 for allocation to 1..16 recipients with the same validation,
rounding and distribution rules. Op 4 still accepts exactly two. Also add op 6,
a fee in basis points. Require operand in 0..10000, ignore other and weights.
Round amount times operand divided by 10000 to nearest integer, ties to even.
Return [fee, amount minus fee]. Examples calculate(5, 3, 0, 2, 0, [1,0,1]) =
[2,0,1], calculate(6, 5, 5000, 1, 0, []) = [2,3].""",
    ],
    "sessions": [
        """Implement a pure session coordinator. step(server, sessions, event, key)
returns a State with fields server, sessions and accepted. sessions maps nonempty
string IDs to integer statuses. Inputs are reachable states starting from server 0
and an empty map. Do not mutate inputs. Reject every unspecified transition with
accepted=false and unchanged state. Accepted events set accepted=true.
Server events ignore key and preserve all sessions. Server states are 0 initializing,
1 ready, 2 processing, 3 error, 4 shutting down. Event 1 initializes 0 to 1.
Event 2 shuts down 1 to 4. Event 3 starts handling 1 to 2. Event 4 succeeds 2 to 1.
Event 5 fails 1 or 2 to 3. Event 6 recovers 3 to 1. State 4 is terminal.
Only introduced events are sent. step(0, {}, 1, "") gives (1, {}, true).
step(3, {}, 4, "") gives (3, {}, false).""",
        """Add session events, allowed only on ready server 1. Preserve server and
every unrelated session. Key is an opaque case-sensitive string. Missing IDs arrive
as "". Event 7 connects a nonempty absent key as status 1 connected. Event 8
disconnects an existing key, removing it. Event 9 authenticates status 1 to 2.
Reject duplicates. step(1, {}, 7, "a") gives (1, {"a":1}, true).""",
        """Add activities with the same ready-server and key rules. Only authenticated
or working sessions may start or stop activities. Status 2 is authenticated with
nothing active, 3 terminal only, 4 preview only, 5 both active. Event 10 opens
terminal, 11 closes terminal, 12 starts preview, 13 stops preview. Reject a start
if already active or a stop if inactive. Preserve the other activity. Disconnect
also works while active. step(1, {"a":5}, 11, "a") gives (1, {"a":4}, true).""",
    ],
}

AXIOM_CARD = """\
Axiom syntax that must be exact:
- Boolean connectives are and, or, and not. There is no implies. Write not (A) or (B).
- Type arguments use brackets: List[U64], Map[Str, U64].
- Bindings are let name: Type = expr;. No let mut. Reassign with name = expr;.
- No backticks and no curly quotes in source.
"""

API = {
    "python": (
        "Python 3, use type annotations and standard library only.",
        "def calculate(op: int, amount: int, operand: int, currency: int, other: int, weights: list[int]) -> list[int]",
        "def step(server: int, sessions: dict[str,int], event: int, key: str) -> dict  # return a dict with the three fields",
    ),
    "typescript": (
        "Strict TypeScript, ES2020 CommonJS, no imports. Return numbers.",
        "export function calculate(op:number, amount:number, operand:number, currency:number, other:number, weights:number[]): number[]",
        "export function step(server:number, sessions:Record<string,number>, event:number, key:string): {server:number, sessions:Record<string,number>, accepted:boolean}",
    ),
    "rust": (
        "Rust 2021, standard library only.",
        "pub fn calculate(op:u64, amount:u64, operand:u64, currency:u64, other:u64, weights:Vec<u64>) -> Vec<u64>",
        """use std::collections::BTreeMap;
pub struct State { pub server:u64, pub sessions:BTreeMap<String,u64>, pub accepted:bool }
pub fn step(server:u64, sessions:BTreeMap<String,u64>, event:u64, key:String) -> State""",
    ),
    "axiom": (
        "Axiom verified-release. Include meaningful behavioral postconditions of your own.",
        "pub fn calculate(op: U64, amount: U64, operand: U64, currency: U64, other: U64, weights: List[U64]) -> List[U64]",
        """struct State { server: U64, sessions: Map[Str, U64], accepted: Bool }
pub fn step(server: U64, sessions: Map[Str, U64], event: U64, key: Str) -> State""",
    ),
}


DECLARATIONS = {"search": search_task, "resolver": resolver_task}


def interface(task):
    if task in DECLARATIONS:
        return DECLARATIONS[task].API["axiom"] + "\n"
    if task in ("cache", "inventory", "calendar"):
        return RULES[task].API["axiom"] + "\n"
    return API["axiom"][1 if task == "money" else 2] + "\n"


def prompt(
    task,
    lang,
    stage,
    previous="",
    feedback="",
    syntax_card=True,
    fixed=False,
    optional_contracts=False,
    fixed_rules=False,
    pair_match=False,
    pair_if=False,
):
    parts = [
        "Return only complete single-file source, no prose, no main or I/O. "
        "Preserve all earlier requirements. No external packages.",
        API[lang][0],
        DECLARATIONS[task].API[lang]
        if task in DECLARATIONS
        else RULES[task].API[lang]
        if task in ("cache", "inventory", "calendar")
        else API[lang][1 if task == "money" else 2],
        *STAGES[task][:stage],
    ]
    if fixed_rules:
        if task not in RULES or fixed or optional_contracts:
            raise ValueError(
                "Fixed rules require a supported task without other contract modes"
            )
        parts.append(RULES[task].public_rules(stage))
        if lang == "axiom":
            function = "calculate" if task == "calendar" else "step"
            parts[0] = (
                f"Return only the contents of the {function} function body, without outer braces. Preserve all earlier requirements. No helpers, imports or I/O."
            )
            parts[1] = (
                "Axiom verified-release. The runner supplies the declaration, braces and immutable postconditions for the public rules."
            )
    if optional_contracts and lang == "axiom":
        if fixed:
            raise ValueError("The fixed interface already asks for ensures")
        parts[1] = "Axiom verified-release."
    if fixed:
        if lang != "axiom":
            raise ValueError("Fixed interfaces require Axiom")
        parts[0] = (
            "Return only source continuing the supplied declaration, no prose, main, I/O or external packages. "
            "Preserve all earlier requirements."
        )
    if lang == "axiom":
        if syntax_card:
            parts.append(AXIOM_CARD)
        parts.append(REFERENCE)
    if pair_if and lang == "axiom" and task == "sessions" and stage == 3:
        parts.append("""Use if/else if for activity transitions. Compare two integer variable names.
Write one branch per accepted pair. Avoid duplicate pairs. Leave other cases unchanged.
Example syntax with unrelated values:
if (action == 20 and current == 6) { next = 7; }
else if (action == 20 and current == 8) { next = 9; }
You can nest this inside a Some(current) arm of a match on map_get.""")
    if pair_match and lang == "axiom" and task == "sessions" and stage == 3:
        parts.append("""Use pair matching for activity transitions. Match two integer variable names.
Write one row per accepted pair. Duplicate pairs are errors. The final _ block is required.
Example syntax with unrelated values:
match (action, current) {
    (20, 6) => { next = 7; },
    (20, 8) => { next = 9; },
    _ => {}
}
You can nest this inside a Some(current) arm of a match on map_get.""")
    if previous:
        parts.extend(["Current source", previous])
    if feedback:
        parts.extend(["Repair using public feedback", feedback])
    if fixed:
        parts.append(
            "The runner already supplies the following prefix. Begin your answer with ensures (...), then the complete function body in braces. Append any private helpers after it. Do not repeat the prefix.\n"
            + interface(task)
        )
    if fixed_rules and lang == "axiom":
        parts.append(
            f"Write only statements inside {function}, including return. Omit the declaration, contracts and outer braces."
        )
    return "\n\n".join(parts)
