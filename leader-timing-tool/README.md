# Leader timing tool

This helper drives the real `tpu-client-next` connection workers scheduler without
sending transactions. Leader tracking and timing logs come from the local
`../solana_2/tpu-client-next` crate selected by the workspace dependencies. Change
the estimator and its logging there; this app contains neither.

The app uses the same shared leader tracker options as `transaction-bench`.
Every 25 ms by default, it submits an empty diagnostic message to the scheduler.
The scheduler updates connections and selects leaders, then a discard broadcaster
drops the message without enqueueing it into any connection worker. QUIC
connections and handshake traffic are real; transaction payloads are never sent.
No funded accounts or transaction signing are required.

Build and run from the repository root:

```shell
cargo build --release -p solana-leader-timing-tool

./target/release/solana-leader-timing-tool \
  --url http://localhost:8899 --duration 60 ws-leader-tracker

./target/release/solana-leader-timing-tool \
  --url "$RPC_URL" --tick-interval-ms 25 --duration 60 \
  yellowstone-leader-tracker "$GRPC_URL" "$GRPC_TOKEN"

./target/release/solana-leader-timing-tool \
  --url "$RPC_URL" custom-leader-tracker 0.0.0.0:10000
```

Put app options before the tracker subcommand. The Yellowstone token is optional.
WebSocket URLs are derived from `--url`, as in `transaction-bench`.
`pinned-leader-tracker HOST:PORT` is also supported, but supplies no slot or
window timing; it is useful only for exercising scheduler connections.

Use `--staked-identity-file PATH` for a validator identity, `--bind HOST:PORT` to
choose the local endpoint, and `--send-fanout N` to change leader selection.
Connection fanout is `N + 1`; `--num-max-open-connections` defaults to 16 and must
be at least the connection fanout. One scheduler runs per process.

Omit `--duration` to run until Ctrl-C. Duration starts after tracker initialization.
The scheduler and shared tracker service are shut down on exit. The tick queue
holds at most one message, and missed ticks are skipped.

Logs go to stderr. Override the default filter with `RUST_LOG`, for example:

```shell
RUST_LOG=info,solana_tpu_client_next=debug \
  ./target/release/solana-leader-timing-tool \
  --url "$RPC_URL" --duration 60 ws-leader-tracker 2>leader-timing.log
```

Log contents and frequency are controlled by `tpu-client-next`; a tick does not
necessarily produce a log line. Scheduler transaction counters count diagnostic
ticks in this app. RTT measurements reflect connections without transaction load.

## Export timing logs to CSV

The parser uses only Python's standard library. From this folder:

```shell
python3 log_to_csv.py err.txt err.csv
```

With no arguments it reads `err.txt` beside the script and writes `err.csv`.
Each `leader_window_estimate` entry becomes one row, in file order, with four columns:

* `slot_id`: the estimated current slot, rather than the triggering event's slot.
* `estimated_slot_duration_ms`: the duration used by the estimator, including its
  fallback value during startup.
* `remaining_window_ms`: estimated leader-window end minus the log timestamp,
  in milliseconds. Negative values are preserved.
* `remaining_window_ms_delta`: current remaining time minus the previous row's
  remaining time, only when both rows belong to the same leader window. The
  logged `window_start_slot` identifies the window, so the slot ID may change.

The delta is empty on the first row, when the window changes, or when either
remaining time is unknown. Positive deltas mean the remaining time increased;
negative deltas mean it decreased. This is a change in remaining time, including
elapsed time between entries, not just a shift in the estimated deadline.
Multiple updates for a slot remain separate rows. Other log records are ignored,
and unavailable values are empty.
