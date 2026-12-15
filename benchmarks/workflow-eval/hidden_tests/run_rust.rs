use serde_json::{from_slice as parse, Value as JsonValue};
use workflow_eval::*;

const LABEL: &str = "Rust";

fn complete_step(
    steps: BTreeMap<String, u64>,
    id: String,
    time: u64,
) -> Result<BTreeMap<String, u64>, String> {
    workflow_eval::complete_step(&steps, &id, time)
}

fn parse_job_spec(bytes: Vec<u8>) -> Result<JobSpec, String> {
    parse_job_spec_json(std::str::from_utf8(&bytes).unwrap())
}

include!("cases.rs");
