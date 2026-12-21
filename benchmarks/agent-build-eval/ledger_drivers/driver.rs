use solution::{step, Account, Event, Ledger};
use std::io::BufRead;
fn event([id, debit, credit, amount, flags, pending, origin]: [u64; 7]) -> Event {
    Event {
        id,
        debit,
        credit,
        amount,
        flags,
        pending,
        origin,
    }
}
fn main() {
    for row in std::io::stdin().lock().lines() {
        let commands: Vec<(u64, [u64; 7], [u64; 7])> = serde_json::from_str(&row.unwrap()).unwrap();
        let mut s = Ledger {
            accounts: Default::default(),
            entries: Default::default(),
            marks: Default::default(),
            error: 0,
        };
        let mut history = Vec::new();
        for (opening, first, second) in commands {
            s = step(s, opening, event(first), event(second));
            let accounts: Vec<_> = s
                .accounts
                .iter()
                .map(
                    |(
                        k,
                        Account {
                            debits,
                            credits,
                            held,
                            incoming,
                        },
                    )| [*k, *debits, *credits, *held, *incoming],
                )
                .collect();
            let entries: Vec<_> = s
                .entries
                .iter()
                .map(|(k, e)| {
                    assert_eq!(*k, e.id);
                    [
                        e.id, e.debit, e.credit, e.amount, e.flags, e.pending, e.origin,
                    ]
                })
                .collect();
            history.push((s.error, accounts, entries));
        }
        println!("{}", serde_json::to_string(&history).unwrap());
    }
}
