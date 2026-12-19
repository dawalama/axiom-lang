# Agent task: implement a session coordinator

Implement a small session coordinator with server and per-session state. The same behavioral contract applies in the Axiom and Rust arms. Do not inspect the existing RDC implementation or any prior RDC audit.

## Interface

The coordinator stores one server state and a map of sessions keyed by session identifier. Server states are initializing, ready, processing, error, and shutting_down. Session states are connected, authenticated, working, and idle. A session also stores whether its terminal and preview are active. Idle sessions are not stored.

Events are initialize, shutdown, handler_start, handler_success, handler_failure, recover, authenticate, terminal_open, terminal_close, preview_start, preview_stop, session_connect(id), and session_disconnect(id). A newly connected session is in `connected`; `idle` means disconnected and is not stored in the session map. Recovery from `error` is explicit and returns the server to `ready`.

Use a deterministic, pure transition core. Adapters, logging, networking, storage, process creation, and UI are out of scope. Both arms expose equivalent Rust-callable transition operations and return equivalent normalized state values.

## Required behavior

1. Only initialize moves the server from initializing to ready.
2. shutdown moves a ready server to shutting_down. No later event can move it out of shutting_down.
3. `handler_start` moves ready to processing. Handler success moves processing to ready. A handler failure moves ready or processing to error. Only `recover` moves error to ready. A later ordinary event must not silently recover the server.
4. A session created by connect starts connected. Authentication moves it to authenticated. Terminal or preview activity is accepted only for an authenticated or already working session.
5. A failed activity request leaves the session and its activity fields unchanged.
6. A successful terminal or preview start moves the session to working.
7. Stopping one activity leaves the session working while the other activity remains active. After the last activity stops, the session becomes authenticated.
8. A session identifier must be present and non-empty on connect. A duplicate identifier is rejected without replacing the existing session.
9. Disconnect removes only the matching session.
10. Rejected events preserve state. Repeating a rejected event has no additional effect.

## Evaluation scope

The hidden suite should test every server state/event pair, every session state/activity pair, identifier edge cases, and event sequences of length one through five. Include failure injection, repeated start/stop requests, concurrent terminal and preview activity, shutdown followed by failing and successful events, and disconnect/reconnect sequences.

Tasks with independent regions may be handled in either order if their resulting state is equivalent. Compare normalized states rather than incidental implementation details.
