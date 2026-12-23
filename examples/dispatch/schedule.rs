//! Run a photo workflow, or read batches of numeric requests from the test harness.
use schedule::schedule;
use std::io::{self, BufRead};

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--cases") {
        for line in io::stdin().lock().lines() {
            let line = line.unwrap();
            let mut values = line.split_whitespace().map(|s| s.parse::<u64>().unwrap());
            let count = values.next().unwrap();
            let states = values.by_ref().take(count as usize).collect();
            let priorities = values.by_ref().take(count as usize).collect();
            let edges = values.collect();
            println!("{:?}", schedule(count, states, edges, priorities));
        }
        return;
    }

    let steps = ["Read photo", "Make thumbnail", "Extract colors", "Publish"];
    let mut states = vec![0; steps.len()];
    let fail = std::env::args().nth(1).as_deref() == Some("--fail");
    loop {
        let plan = schedule(
            steps.len() as u64,
            states.clone(),
            vec![1, 0, 2, 0, 3, 1, 3, 2],
            vec![1, 4, 2, 9],
        );
        let (&next, statuses) = plan.split_last().expect("cycle in workflow");
        for (step, &status) in steps.iter().zip(statuses) {
            println!(
                "{step:18} {}",
                ["waiting", "done", "failed", "blocked", "ready"][status as usize]
            );
        }
        let Some(step) = steps.get(next as usize) else {
            break;
        };
        println!("Next → {step}\n");
        states[next as usize] = if fail && next == 1 { 2 } else { 1 };
    }
}
