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
    let mode = std::env::args().nth(1);
    let mut cancelled = false;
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
                ["waiting", "done", "failed", "blocked", "ready", "cancelled"][status as usize]
            );
        }
        let Some(step) = steps.get(next as usize) else {
            if states[1] == 5 {
                println!("Retry requested → Make thumbnail\n");
                states[1] = 6;
                continue;
            }
            break;
        };
        println!("Next → {step}\n");
        states[next as usize] = match (mode.as_deref(), next) {
            (Some("--fail"), 1) => 2,
            (Some("--recover"), 1) if !cancelled => {
                cancelled = true;
                5
            }
            _ => 1,
        };
    }
}
