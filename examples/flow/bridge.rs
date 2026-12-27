// The board protocol uses one JSON object per line. Flow uses numeric
// arguments and fixed tags. No command is evaluated as code.
use axiom_rt::json::{parse, JsonValue as Value};
use studio::*;

fn board_command(raw: &str) -> Option<Value> {
    let data = parse(raw.as_bytes()).ok()?;
    let command = data["command"].as_str()?;
    let expected = data["expected"].as_u64()?;
    if command == "production" {
        let plan = production(
            Board::parse_json_value(&data["board"]).ok()?,
            expected,
            Artwork::parse_json_value(&data["actual"]).ok()?,
            Artwork::parse_json_value(&data["reviewed"]).ok()?,
            Artwork::parse_json_value(&data["accepted"]).ok()?,
        );
        return Some(plan.to_json_value());
    }
    let brief = Brief::parse_json_value(&data["brief"]).ok()?;
    let b = if command == "create" {
        draft()
    } else {
        let prior = Board::parse_json_value(&data["board"]).ok()?;
        let old = Brief::parse_json_value(&data["previous"]).ok()?;
        let op = match command {
            "edit" => Operation::Edit,
            "approve" => Operation::Approve,
            "build" => Operation::Build,
            "publish" => Operation::Publish,
            _ => return None,
        };
        let rev = prior.revision;
        let next = advance_board(prior, old, brief, op, expected);
        if next.revision == rev {
            return None;
        }
        next
    };
    Some(board_view(b).to_json_value())
}
use std::io::{self, BufRead};

fn number(s: &str) -> u64 {
    s.parse().expect("expected unsigned integer")
}

fn flag(s: &str) -> bool {
    match s {
        "1" => true,
        "0" => false,
        _ => panic!("expected flag"),
    }
}

fn main() {
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        if let Some(raw) = line.strip_prefix("board ") {
            println!("{}", board_command(raw).unwrap_or(Value::Null));
            continue;
        }
        let fields: Vec<_> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["render", remaining, approved] => {
                let request = Request {
                    amount: 1,
                    remaining: number(remaining),
                    approved: flag(approved),
                    cancelled: false,
                };
                let rule = Policy {
                    minimum: 100,
                    review_at: 0,
                    attempts: 1,
                };
                let advice = Advice {
                    proceed: false,
                    confidence: 0,
                };
                println!("{:?}", authorize(request, advice, rule));
            }
            ["schedule", index, attempts, granted, event, last] => {
                let event = match *event {
                    "Done" => Step::Done,
                    "Skipped" => Step::Skipped,
                    "Retry" => Step::Retry,
                    "Waiting" => Step::Waiting,
                    "Refused" => Step::Refused,
                    "Failed" => Step::Failed,
                    "Cancelled" => Step::Cancelled,
                    "Rejected" => Step::Rejected,
                    _ => panic!("unknown event"),
                };
                let next = schedule(
                    number(index),
                    number(attempts),
                    flag(granted),
                    event,
                    flag(last),
                );
                println!(
                    "{} {} {} {:?}",
                    next.index, next.attempts, next.approved as u8, next.status
                );
            }
            ["resume", waiting, terminal, event] => {
                let cmd = match *event {
                    "advance" => Command::Advance,
                    "approve" => Command::Approve,
                    "reject" => Command::Reject,
                    "cancel" => Command::Cancel,
                    _ => panic!("unknown command"),
                };
                println!("{:?}", resume(flag(waiting), flag(terminal), cmd));
            }
            ["inputs", required, expected, recorded, edges @ ..] => {
                assert_eq!(edges.len() % 3, 0);
                let mut state = Inputs {
                    active: false,
                    blocked: false,
                };
                for edge in edges.chunks_exact(3) {
                    let kind = match edge[0] {
                        "always" => Edge::Always,
                        "fast" => Edge::Fast,
                        "manual" => Edge::Manual,
                        _ => panic!("unknown edge"),
                    };
                    let selected = enabled(edge[1] != "Skipped", flag(edge[2]), kind);
                    state = observe(state, selected, edge[1] == "Done");
                }
                println!(
                    "{:?}",
                    readiness(state, flag(required), number(expected), number(recorded))
                );
            }
            ["step", amount, remaining, approved, observed, proceed, confidence, minimum, review, attempts, used, failures, cancelled] =>
            {
                let rule = Policy {
                    minimum: number(minimum),
                    review_at: number(review),
                    attempts: number(attempts),
                };
                let advice = Advice {
                    proceed: eligible_hint(flag(observed), flag(proceed)),
                    confidence: number(confidence),
                };
                let request = Request {
                    amount: number(amount),
                    remaining: number(remaining),
                    approved: flag(approved),
                    cancelled: flag(cancelled),
                };
                let fast = automatic(advice.clone(), rule.clone(), request.amount);
                let r = execute(
                    request,
                    advice,
                    rule,
                    number(used),
                    simulated_success(number(used), number(failures)),
                );
                println!(
                    "{} {:?} {} {}",
                    fast as u8, r.outcome, r.remaining, r.attempts
                );
            }
            _ => panic!("bad request"),
        }
    }
}
