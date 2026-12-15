// Run the shared workflow fixtures against a fresh Axiom rust-lib build.
use axiom_rt::json::{parse, JsonValue};
use std::collections::BTreeMap;
use workflow_v8::*;

fn state(value: &JsonValue) -> JobState {
    match value.as_str().unwrap() {
        "Pending" => JobState::Pending,
        "Running" => JobState::Running,
        "Retrying" => JobState::Retrying,
        "Completed" => JobState::Completed,
        "Failed" => JobState::Failed,
        "Cancelled" => JobState::Cancelled,
        other => panic!("unknown job state {other}"),
    }
}

fn expected<T: PartialEq>(
    case: &JsonValue,
    actual: Result<T, String>,
    decode: impl FnOnce(&JsonValue) -> T,
) -> bool {
    match (case.get("expect_ok"), case.get("expect_err")) {
        (Some(value), None) => actual == Ok(decode(value)),
        (None, Some(JsonValue::Bool(true))) => actual.is_err(),
        _ => panic!("invalid expectation for {}", case["id"]),
    }
}

fn passes(case: &JsonValue) -> bool {
    let a = &case["args"];
    let n = |index: usize| a[index].as_u64().unwrap();
    match case["fn"].as_str().unwrap() {
        "is_terminal" => is_terminal(state(&a[0])) == case["expect"].as_bool().unwrap(),
        "start_job" => expected(case, start_job(state(&a[0]), n(1), n(2)), state),
        "cancel_job" => expected(case, cancel_job(state(&a[0])), state),
        "admin_resume_job" => expected(
            case,
            admin_resume_job(state(&a[0]), a[1].as_bool().unwrap()),
            state,
        ),
        "record_failure" => expected(case, record_failure(state(&a[0]), n(1), n(2)), |v| {
            FailTransition {
                next_state: state(&v["next_state"]),
                next_attempts: v["next_attempts"].as_u64().unwrap(),
            }
        }),
        "retry_backoff_ms" => retry_backoff_ms(n(0), n(1)) == case["expect"].as_u64().unwrap(),
        "complete_step_sequence" => {
            assert_eq!(case["expect"], "ok_frame_then_err");
            let id = a[0].as_str().unwrap().to_owned();
            let mut steps = BTreeMap::from([("step_1".to_owned(), 1_700_000_000)]);
            let updated = complete_step(steps.clone(), id.clone(), n(1)).unwrap();
            steps.insert(id.clone(), n(1));
            updated == steps && complete_step(updated, id, n(1)).is_err()
        }
        other => panic!("unknown workflow operation {other}"),
    }
}

fn main() {
    let suite = parse(include_bytes!("adversarial_workflow.json")).unwrap();
    let cases = suite["cases"].as_array().unwrap();
    let boundary = suite["json_boundary_cases"].as_array().unwrap();
    assert_eq!((cases.len(), boundary.len()), (24, 6));
    for case in cases {
        assert!(passes(case), "{}", case["id"]);
    }
    for case in boundary {
        let bytes = case["json"].as_str().unwrap().as_bytes().to_vec();
        assert_eq!(
            parse_job_spec(bytes).is_ok(),
            case["expect_ok"].as_bool().unwrap(),
            "{}",
            case["id"]
        );
    }
    println!("Axiom workflow 30/30 passed");
}
