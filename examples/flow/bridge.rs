// Private line protocol. Only fixed tags and unsigned decimal values cross it.
use flow::*;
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
        let fields: Vec<_> = line.split_whitespace().collect();
        match fields.as_slice() {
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
            ["step", amount, remaining, approved, proceed, confidence, minimum, review, attempts, used, success, cancelled] =>
            {
                let rule = Policy {
                    minimum: number(minimum),
                    review_at: number(review),
                    attempts: number(attempts),
                };
                let advice = Advice {
                    proceed: flag(proceed),
                    confidence: number(confidence),
                };
                let request = Request {
                    amount: number(amount),
                    remaining: number(remaining),
                    approved: flag(approved),
                    cancelled: flag(cancelled),
                };
                let fast = automatic(advice.clone(), rule.clone(), request.amount);
                let r = execute(request, advice, rule, number(used), flag(success));
                println!(
                    "{} {:?} {} {}",
                    fast as u8, r.outcome, r.remaining, r.attempts
                );
            }
            _ => panic!("bad request"),
        }
    }
}
