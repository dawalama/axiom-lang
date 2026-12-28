use revision::{decide_checked, revise, Lease};
use std::io::{self, BufRead};

fn main() {
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut parts = line.split_whitespace();
        let op = parts.next().unwrap();
        let mut args = parts.map(|v| v.parse::<u64>().unwrap());
        let mut next = || args.next().unwrap();
        let state = Lease {
            attempt: next(),
            active: next() == 1,
            deadline: next(),
            closed: next() == 1,
        };
        match op {
            "edit" => println!("{:?}", revise(state, next() == 1, next(), next())),
            "lease" => {
                let decision = decide_checked(state, next(), next(), next(), next() == 1).unwrap();
                println!("{decision:?}");
            }
            _ => panic!("unknown decision"),
        }
    }
}
