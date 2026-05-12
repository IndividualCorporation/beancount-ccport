# Roadmap progress

Tracks the autonomous porting loop. Each iteration reads this file, makes forward progress, and updates it. Stop conditions: all milestones `done`, or `iteration` ≥ 100.

```yaml
iteration: 2
last_update: 2026-05-13
current_milestone: M1
stop: false
stop_reason: ""
```

## Milestones

Each milestone has three states: `not_started`, `planned` (a plan file exists), `in_progress` (subagent has started executing the plan), `done` (definition-of-done met).

- [ ] **M1 — `_parser.so` drop-in**
  - status: `in_progress`
  - plan: `docs/superpowers/plans/2026-05-12-M1-parser-drop-in-plan.md`
  - notes: Group 1 (Bootstrap) complete — workspace `Cargo.toml`, `rust-toolchain.toml` (stable 1.95.0), `crates/beancount/` skeleton, `crates/beancount-py/` cdylib skeleton, `pyproject.toml` (maturin), `build.rs` (lalrpop no-op). Both `cargo build -p beancount` and `cargo build -p beancount-py` are clean; `maturin build --release` produces `target/wheels/beancount_rs_parser-0.0.1-cp39-abi3-manylinux_2_34_x86_64.whl`. Installed `maturin 1.13.3` and `uv 0.11.13` via `pipx`. Remaining: Groups 2 (de-risk spikes), 3 (Lexer), 4 (Layout), 5 (Builder trait), 6 (Grammar), 7 (PyO3 facade), 8 (Error recovery), 9 (Verification). Deferred items still flagged in plan: parser microbenchmark, lex() output parity, hashsrc compat, UTF-8 accounts, streaming I/O.
- [ ] **M2 — Booking in Rust**
  - status: `not_started`
  - plan: _none yet_
- [ ] **M3 — Core value types in Rust**
  - status: `not_started`
  - plan: _none yet_
- [ ] **M4 — Pure-Rust loader + ops**
  - status: `not_started`
  - plan: _none yet_
- [ ] **M5 — Plugin system**
  - status: `not_started`
  - plan: _none yet_
- [ ] **M6 — Realization, prices, display**
  - status: `not_started`
  - plan: _none yet_
- [ ] **M7 — scripts (CLI binaries)**
  - status: `not_started`
  - plan: _none yet_
- [ ] **M8 — Release**
  - status: `not_started`
  - plan: _none yet_

## Iteration log

| # | Date | Subagent task | Result |
|---|------|---------------|--------|
| 1 | 2026-05-12 | Plan M1 via writing-plans | Saved plan with 9 task groups; front-loaded the four roadmap risks (indent lexing, decimal precision, PyO3 round-trip, error recovery) as Group 2 spikes. |
| 2 | 2026-05-12 | Execute M1 Group 1 (Bootstrap) | Completed all 6 tasks of Group 1: stable Rust toolchain pinned, workspace + 2 crate skeletons, maturin pyproject, lalrpop build.rs. Both crates build clean; maturin produces an abi3 wheel. Installed missing `maturin` and `uv` via `pipx`. |

## Loop rules

- Parent reads PROGRESS.md → picks the next forward step → spawns a fresh subagent (`claude`) → waits → updates PROGRESS.md → ScheduleWakeup.
- "Next forward step" for the current milestone:
  - If status=`not_started`: spawn a planning subagent (writing-plans skill → creates plan file → sets status=`planned`).
  - If status=`planned` or `in_progress`: spawn an execution subagent (reads plan → executes the next unfinished task batch → updates plan file checkboxes and PROGRESS.md status).
  - If status=`done`: advance `current_milestone` to the next one.
- Stop when `current_milestone` would advance past M8, or when `iteration >= 100`.
- If parent context gets crowded, write a recap memory before next wakeup.
