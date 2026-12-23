# RDC supervised sessions and task assignment

**Axiom 0.11.0 · Z3 5.5.0.** This audit models selected decision rules in Remote Development Control (RDC). The models do not prove the Python implementation correct; targeted Python reproduction and tests provide separate evidence.

## Findings

### Server event state machine

The audit reproduces four findings in `server/state_machine.py`:

1. Events could be handled while the server was initializing or shutting down; a handler error after shutdown could then be followed by an ordinary event that silently returned the server to ready.
2. Unauthenticated sessions could request terminal or preview activity.
3. Stopping one activity could mark a session authenticated while the other activity remained active.
4. Connect accepted missing identifiers and could replace a session with a duplicate identifier.

The RDC fixes add lifecycle and authentication gates and adjusts activity/session transitions. The Python regression suite exercises these cases. The Axiom status model below is a separate model of supervised-session controls; it does not formally verify this Python event handler.

### Supervised-session status model

The Axiom model specifies the initial pending state and status gates around starting, continuing review, cancellation, agent outcomes, and restoring review state after a failed continuation. It passes `verified-release` with 142 proved, zero failed, and zero unknown obligations. Mutation audit kills 58/58 generated mutations. The three model tests pass.

### Project-scoped task claim

In RDC revision `bb209ad`, `_assign_tasks()` skips pending work for a busy project, then calls `TaskRepository.claim_next(project)`. The repository query selects the globally highest-priority pending task; the argument is stored as `assigned_to` and does not scope the selection. The scheduler ignores the returned task and launches the pending-list candidate. With Alpha busy and pending tasks in Alpha and Beta, this claims Alpha’s task for Beta while launching Beta’s task.

`orchestrator_claim_counterexample.ax` records the source behavior and an expected project-matching postcondition. Its failed obligation and solver counterexample demonstrate the mismatch. A model of project-scoped claims in `orchestrator_claim_scoped.ax` passes `verified-release` with 33 proved, zero failed, and zero unknown obligations. The repository contract specifies which task to claim when the selected project has pending work. The caller proof depends only on that contract. Both tests pass and the mutation audit kills 10/10 generated mutations.

## Reproduction and fix status

The scheduler mismatch also reproduces by running RDC’s `_assign_tasks()` with isolated fake repositories that implement the repository query’s global selection rule. It leaves the Alpha task `in_progress` and assigned to Beta while spawning Beta’s task. The RDC fix adds an exact task-ID/project/status compare-and-claim operation and checks the returned claim before launching.

The focused RDC suite covers both findings and passes **26 tests**: `tests/test_orchestrator_assignment.py` and `tests/test_state_machine_events.py`. The fixes are committed on `origin/main`: [75e1ace](https://github.com/dawalama/remote-dev-control/commit/75e1ace) addresses the server state machine, and [7ce6230](https://github.com/dawalama/remote-dev-control/commit/7ce6230) addresses project-scoped task assignment. Both are ancestors of the RDC 0.7.0 release commit [3d0cd7d](https://github.com/dawalama/remote-dev-control/commit/3d0cd7d). The focused suite was rerun against that committed checkout.

## Scope

Axiom verifies the contracts in these abstract models, not the Python source, database transaction behavior, operating-system processes, or asynchronous interleavings. The direct reproducer and Python regression suite are separate checks. The Axiom counterexample is a model-level witness matched against the inspected repository query and reproduced scheduler path.
