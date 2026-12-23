//! A single mailbox owns the job. Workers only receive snapshots.
use job::{deliver, Job};
use std::{sync::mpsc, thread};

#[derive(Clone, Copy, Debug)]
enum Message {
    Claim(u64, u64),
    Finish(u64, u64),
    Timeout(u64, u64),
}

use Message::*;

fn apply(job: Job, msg: Message) -> Job {
    match msg {
        Claim(w, t) => deliver(job, 0, w, t),
        Finish(w, t) => deliver(job, 1, w, t),
        Timeout(w, t) => deliver(job, 2, w, t),
    }
}

fn initial() -> Job {
    Job {
        owner: 0,
        attempt: 0,
        done: false,
    }
}

type Mailbox = mpsc::Sender<(Message, mpsc::Sender<Job>)>;

type History = Vec<(Message, Job)>;

fn start(history: History) -> (Mailbox, thread::JoinHandle<History>) {
    let (tx, rx) = mpsc::channel::<(Message, mpsc::Sender<Job>)>();
    let handle = thread::spawn(move || {
        let mut job = history
            .iter()
            .fold(initial(), |state, (msg, _)| apply(state, *msg));
        let mut log = history;
        for (msg, reply) in rx {
            job = apply(job, msg);
            log.push((msg, job.clone()));
            // A disconnected client must not stop the dispatcher.
            let _ = reply.send(job.clone());
        }
        log
    });
    (tx, handle)
}

fn send(tx: &Mailbox, msg: Message) -> Job {
    let (reply, rx) = mpsc::channel();
    tx.send((msg, reply)).unwrap();
    rx.recv().unwrap()
}

fn race(trace: bool) {
    let (tx, handle) = start(vec![]);
    let first = thread::scope(|s| {
        let a = s.spawn(|| send(&tx, Claim(1, 0)));
        let b = s.spawn(|| send(&tx, Claim(2, 0)));
        let first = a.join().unwrap();
        assert_eq!(first, b.join().unwrap());
        first
    });
    assert_eq!(first.attempt, 1);
    eprintln!("Worker {} wins the first lease.", first.owner);
    let other = 3 - first.owner;
    assert_eq!(send(&tx, Timeout(first.owner, 1)).owner, 0);
    let second = send(&tx, Claim(other, 0));
    assert_eq!((second.owner, second.attempt), (other, 2));
    drop(tx);
    let (tx, restarted) = start(handle.join().unwrap());
    assert_eq!(send(&tx, Finish(first.owner, 1)), second);
    eprintln!("After restart, the late result is ignored. Worker {other} still owns attempt 2.");
    assert!(send(&tx, Finish(other, 2)).done);
    drop(tx);
    let log = restarted.join().unwrap();
    if trace {
        println!("dispatch-v1");
        for (msg, job) in log {
            let (event, worker, ticket) = match msg {
                Claim(w, t) => ("claim", w, t),
                Finish(w, t) => ("finish", w, t),
                Timeout(w, t) => ("timeout", w, t),
            };
            println!(
                "{event} {worker} {ticket} {} {} {}",
                job.owner, job.attempt, job.done
            );
        }
    }
}

// Independent reference model. Each variant contains only the data that
// phase needs. Exhausted and complete jobs absorb every message.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Waiting(u64),
    Running(u64, u64),
    Finished(u64),
    Exhausted,
}
use Phase::*;

impl Phase {
    fn next(self, msg: Message) -> Self {
        match (self, msg) {
            (Waiting(n), Claim(w, 0)) => Running(w, n + 1),
            (Running(w, n), Finish(sender, id)) if (sender, id) == (w, n) => Finished(n),
            (Running(w, n), Timeout(sender, id)) if (sender, id) == (w, n) => {
                if n == 3 {
                    Exhausted
                } else {
                    Waiting(n)
                }
            }
            _ => self,
        }
    }

    fn snapshot(self) -> Job {
        match self {
            Waiting(n) => Job {
                attempt: n,
                ..initial()
            },
            Running(w, n) => Job {
                owner: w,
                attempt: n,
                done: false,
            },
            Finished(n) => Job {
                done: true,
                attempt: n,
                ..initial()
            },
            Exhausted => Job {
                attempt: 3,
                ..initial()
            },
        }
    }
}

fn graph() {
    // Breadth first traversal keeps a shortest reproducer for each state.
    let mut states = vec![(Waiting(0), Vec::new())];
    let mut rows = Vec::new();
    while rows.len() < states.len() {
        let (phase, history) = states[rows.len()].clone();
        let job = history.iter().copied().fold(initial(), apply);
        assert_eq!(job, phase.snapshot());
        let mut edges = Vec::new();
        for event in [Claim, Finish, Timeout] {
            for worker in 1..=2 {
                for ticket in 0..=3 {
                    let msg = event(worker, ticket);
                    let next = phase.next(msg);
                    let actual = apply(job.clone(), msg);
                    assert_eq!(actual, next.snapshot(), "Replay {history:?} then {msg:?}");
                    let index = states
                        .iter()
                        .position(|(p, _)| *p == next)
                        .unwrap_or_else(|| {
                            let mut path = history.clone();
                            path.push(msg);
                            states.push((next, path));
                            states.len() - 1
                        });
                    edges.push(index);
                }
            }
        }
        rows.push(format!(
            "  [{}, {}, {}, {:?}]",
            job.owner, job.attempt, job.done, edges
        ));
    }
    assert_eq!(rows.len(), 13);
    println!(
        "// Generated by examples/dispatch/run.sh --graph\nconst dispatchStates = [\n{}\n];",
        rows.join(",\n")
    );
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--graph") {
        graph();
    } else {
        race(std::env::args().nth(1).as_deref() == Some("--trace"));
    }
}
