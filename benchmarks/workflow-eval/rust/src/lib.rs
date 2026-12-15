use serde::Deserialize;
use std::collections::BTreeMap;

const MAX_RETRIES_LIMIT: u64 = 10;
const MAX_ATTEMPTS_LIMIT: u64 = 11;
const MIN_STEP_COUNT: u64 = 1;
const MAX_STEP_COUNT: u64 = 100;
const MAX_JOB_ID_BYTES: usize = 64;
const MIN_BASE_DELAY_MS: u64 = 100;
const MAX_BASE_DELAY_MS: u64 = 60_000;
const MAX_BACKOFF_MS: u64 = 300_000;

/// Lifecycle state of a workflow job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Pending,
    Running,
    Retrying,
    Completed,
    Failed,
    Cancelled,
}

/// Result of recording a step failure for a running job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailTransition {
    pub next_state: JobState,
    pub next_attempts: u64,
}

/// Validated specification for a submitted workflow job.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct JobSpec {
    pub job_id: String,
    pub max_retries: u64,
    pub total_steps: u64,
    pub base_delay_ms: u64,
}

/// Returns `true` iff `state` is terminal (`Completed`, `Failed`, or `Cancelled`).
pub fn is_terminal(state: JobState) -> bool {
    matches!(
        state,
        JobState::Completed | JobState::Failed | JobState::Cancelled
    )
}

/// Transitions a `Pending` or `Retrying` job to `Running` when retry budget remains.
pub fn start_job(state: JobState, attempts: u64, max_retries: u64) -> Result<JobState, String> {
    if max_retries > MAX_RETRIES_LIMIT || attempts > MAX_ATTEMPTS_LIMIT {
        return Err("retry parameters out of bounds".to_string());
    }
    if matches!(state, JobState::Pending | JobState::Retrying) && attempts <= max_retries {
        Ok(JobState::Running)
    } else {
        Err("cannot start job in current state or retry budget exhausted".to_string())
    }
}

/// Records a failure on a `Running` job and transitions to `Retrying` or `Failed`.
pub fn record_failure(
    state: JobState,
    attempts: u64,
    max_retries: u64,
) -> Result<FailTransition, String> {
    if max_retries > MAX_RETRIES_LIMIT || attempts > MAX_ATTEMPTS_LIMIT {
        return Err("retry parameters out of bounds".to_string());
    }
    if state != JobState::Running || attempts > max_retries {
        return Err("can only record failure for a running job within retry budget".to_string());
    }

    let next_attempts = attempts + 1;
    let next_state = if next_attempts <= max_retries {
        JobState::Retrying
    } else {
        JobState::Failed
    };

    Ok(FailTransition {
        next_state,
        next_attempts,
    })
}

/// Cancels any non-terminal job; terminal states remain immutable.
pub fn cancel_job(state: JobState) -> Result<JobState, String> {
    if is_terminal(state) {
        Err("cannot cancel a job in a terminal state".to_string())
    } else {
        Ok(JobState::Cancelled)
    }
}

/// Records completion of `step_id` idempotently while preserving all existing entries.
pub fn complete_step(
    done_steps: &BTreeMap<String, u64>,
    step_id: &str,
    finished_at: u64,
) -> Result<BTreeMap<String, u64>, String> {
    if done_steps.contains_key(step_id) {
        return Err("step already completed".to_string());
    }
    let mut updated = done_steps.clone();
    updated.insert(step_id.to_string(), finished_at);
    Ok(updated)
}

/// Computes bounded linear retry backoff capped at 300,000 ms.
pub fn retry_backoff_ms(base_ms: u64, attempt: u64) -> u64 {
    base_ms
        .saturating_mul(attempt.saturating_add(1))
        .min(MAX_BACKOFF_MS)
}

/// Parses and validates a JSON `JobSpec` at the ingestion trust boundary.
pub fn parse_job_spec_json(raw: &str) -> Result<JobSpec, String> {
    let spec: JobSpec =
        serde_json::from_str(raw).map_err(|err| format!("invalid job spec json: {err}"))?;

    if spec.job_id.is_empty() || spec.job_id.len() > MAX_JOB_ID_BYTES {
        return Err("job_id must be 1..=64 UTF-8 bytes".to_string());
    }
    if spec.max_retries > MAX_RETRIES_LIMIT {
        return Err("max_retries must be in 0..=10".to_string());
    }
    if !(MIN_STEP_COUNT..=MAX_STEP_COUNT).contains(&spec.total_steps) {
        return Err("total_steps must be in 1..=100".to_string());
    }
    if !(MIN_BASE_DELAY_MS..=MAX_BASE_DELAY_MS).contains(&spec.base_delay_ms) {
        return Err("base_delay_ms must be in 100..=60000".to_string());
    }

    Ok(spec)
}

/// Returns whether a job in `state` can be requeued (Ticket 8: admins may requeue `Failed`).
pub fn can_requeue(state: JobState, is_admin: bool) -> bool {
    matches!(state, JobState::Retrying) || (state == JobState::Failed && is_admin)
}

/// Allows an administrator to resume a `Failed` job back to `Pending`.
pub fn admin_resume_job(state: JobState, is_admin: bool) -> Result<JobState, String> {
    if state == JobState::Failed && is_admin {
        Ok(JobState::Pending)
    } else {
        Err("only admins can resume failed jobs".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket1_terminal_states() {
        assert!(!is_terminal(JobState::Pending));
        assert!(!is_terminal(JobState::Running));
        assert!(!is_terminal(JobState::Retrying));
        assert!(is_terminal(JobState::Completed));
        assert!(is_terminal(JobState::Failed));
        assert!(is_terminal(JobState::Cancelled));
    }

    #[test]
    fn ticket2_start_job_transitions() {
        assert_eq!(start_job(JobState::Pending, 0, 3), Ok(JobState::Running));
        assert_eq!(start_job(JobState::Retrying, 3, 3), Ok(JobState::Running));
        assert!(start_job(JobState::Pending, 4, 3).is_err());
        assert!(start_job(JobState::Running, 0, 3).is_err());
        assert!(start_job(JobState::Completed, 0, 3).is_err());
        assert!(start_job(JobState::Failed, 0, 3).is_err());
        assert!(start_job(JobState::Cancelled, 0, 3).is_err());
        assert!(start_job(JobState::Pending, 0, 11).is_err());
    }

    #[test]
    fn ticket3_record_failure_transitions() {
        assert_eq!(
            record_failure(JobState::Running, 0, 2),
            Ok(FailTransition {
                next_state: JobState::Retrying,
                next_attempts: 1,
            })
        );
        assert_eq!(
            record_failure(JobState::Running, 2, 2),
            Ok(FailTransition {
                next_state: JobState::Failed,
                next_attempts: 3,
            })
        );
        assert_eq!(
            record_failure(JobState::Running, 0, 0),
            Ok(FailTransition {
                next_state: JobState::Failed,
                next_attempts: 1,
            })
        );
        assert!(record_failure(JobState::Pending, 0, 2).is_err());
        assert!(record_failure(JobState::Retrying, 1, 2).is_err());
        assert!(record_failure(JobState::Running, 3, 2).is_err());
    }

    #[test]
    fn ticket4_cancel_job_terminal_immutability() {
        assert_eq!(cancel_job(JobState::Pending), Ok(JobState::Cancelled));
        assert_eq!(cancel_job(JobState::Running), Ok(JobState::Cancelled));
        assert_eq!(cancel_job(JobState::Retrying), Ok(JobState::Cancelled));
        assert!(cancel_job(JobState::Completed).is_err());
        assert!(cancel_job(JobState::Failed).is_err());
        assert!(cancel_job(JobState::Cancelled).is_err());
    }

    #[test]
    fn ticket5_complete_step_idempotence_and_frame() {
        let mut initial = BTreeMap::new();
        initial.insert("step_1".to_string(), 100);

        let updated = complete_step(&initial, "step_2", 250).expect("new step succeeds");
        assert_eq!(updated.get("step_1"), Some(&100));
        assert_eq!(updated.get("step_2"), Some(&250));
        assert_eq!(initial.len(), 1);

        let dup = complete_step(&updated, "step_1", 999);
        assert_eq!(dup, Err("step already completed".to_string()));
    }

    #[test]
    fn ticket6_retry_backoff_linear_and_capped() {
        assert_eq!(retry_backoff_ms(1000, 0), 1000);
        assert_eq!(retry_backoff_ms(1000, 2), 3000);
        assert_eq!(retry_backoff_ms(60_000, 4), 300_000);
        assert_eq!(retry_backoff_ms(60_000, 10), 300_000);
    }

    #[test]
    fn ticket7_parse_job_spec_json_valid_and_invalid() {
        let valid = r#"{
            "job_id": "wf_order_42",
            "max_retries": 3,
            "total_steps": 5,
            "base_delay_ms": 1000
        }"#;
        assert_eq!(
            parse_job_spec_json(valid),
            Ok(JobSpec {
                job_id: "wf_order_42".to_string(),
                max_retries: 3,
                total_steps: 5,
                base_delay_ms: 1000,
            })
        );

        let boundary = format!(
            r#"{{"job_id":"{}","max_retries":10,"total_steps":100,"base_delay_ms":60000}}"#,
            "a".repeat(64)
        );
        assert!(parse_job_spec_json(&boundary).is_ok());

        // Reject empty job_id, >64 byte job_id, floats, negatives, out-of-range, missing fields
        assert!(parse_job_spec_json(
            r#"{"job_id":"","max_retries":3,"total_steps":5,"base_delay_ms":1000}"#
        )
        .is_err());
        assert!(parse_job_spec_json(&format!(
            r#"{{"job_id":"{}","max_retries":3,"total_steps":5,"base_delay_ms":1000}}"#,
            "a".repeat(65)
        ))
        .is_err());
        assert!(parse_job_spec_json(
            r#"{"job_id":"wf_1","max_retries":3.0,"total_steps":5,"base_delay_ms":1000}"#
        )
        .is_err());
        assert!(parse_job_spec_json(
            r#"{"job_id":"wf_1","max_retries":-1,"total_steps":5,"base_delay_ms":1000}"#
        )
        .is_err());
        assert!(parse_job_spec_json(
            r#"{"job_id":"wf_1","max_retries":11,"total_steps":5,"base_delay_ms":1000}"#
        )
        .is_err());
        assert!(parse_job_spec_json(
            r#"{"job_id":"wf_1","max_retries":3,"total_steps":0,"base_delay_ms":1000}"#
        )
        .is_err());
        assert!(parse_job_spec_json(
            r#"{"job_id":"wf_1","max_retries":3,"total_steps":101,"base_delay_ms":1000}"#
        )
        .is_err());
        assert!(parse_job_spec_json(
            r#"{"job_id":"wf_1","max_retries":3,"total_steps":5,"base_delay_ms":99}"#
        )
        .is_err());
        assert!(parse_job_spec_json(
            r#"{"job_id":"wf_1","max_retries":3,"total_steps":5,"base_delay_ms":60001}"#
        )
        .is_err());
        assert!(parse_job_spec_json(r#"{"job_id":"wf_1","max_retries":3}"#).is_err());
    }

    #[test]
    fn ticket8_admin_resume_and_can_requeue() {
        assert_eq!(
            admin_resume_job(JobState::Failed, true),
            Ok(JobState::Pending)
        );
        assert!(admin_resume_job(JobState::Failed, false).is_err());
        assert!(admin_resume_job(JobState::Completed, true).is_err());
        assert!(admin_resume_job(JobState::Cancelled, true).is_err());
        assert!(admin_resume_job(JobState::Pending, true).is_err());

        assert!(can_requeue(JobState::Retrying, false));
        assert!(can_requeue(JobState::Retrying, true));
        assert!(can_requeue(JobState::Failed, true));
        assert!(!can_requeue(JobState::Failed, false));
        assert!(!can_requeue(JobState::Completed, true));
        assert!(!can_requeue(JobState::Cancelled, true));
        assert!(!can_requeue(JobState::Pending, true));
        assert!(!can_requeue(JobState::Running, true));
    }
}
