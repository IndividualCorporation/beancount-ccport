# Roadmap progress

Tracks the autonomous porting loop. Each iteration reads this file, makes forward progress, and updates it. Stop conditions: all milestones `done`, or `iteration` ≥ 100.

```yaml
iteration: 3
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
  - notes: Group 1 (Bootstrap) ✓, Group 2 Tasks 2.1/2.2/2.3 ✓ — Task 2.4 (indent layout spike) and Groups 3-9 remain. All three risk spikes pass: PyO3 round-trip into `grammar.Builder().posting(...)` returns a `Posting` NamedTuple cleanly; `rust_decimal` parses all 12,594 numeric literals in `examples/example.beancount` (96-bit fixed precision is sufficient); logos + lalrpop integrate on a toy `Sum + Term` grammar. Required env for PyO3 spike: `PYO3_PYTHON=../beancount/.venv/bin/python3` and `PYTHONPATH=../beancount:../beancount/.venv/lib/python3.14/site-packages` (the upstream editable install's `_beancount_editable_loader` rebuilds via meson on import, so we bypass it by pointing PYTHONPATH at the upstream source root after `make build` copies `_parser*.so` into `beancount/parser/`). Build-config decision: moved `extension-module` PyO3 feature off the workspace dep and onto `beancount-py` only, so `cargo test --features spikes` can link libpython. Deferred items still flagged in plan: parser microbenchmark, lex() output parity, hashsrc compat, UTF-8 accounts, streaming I/O.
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
| 3 | 2026-05-13 | Execute M1 Group 2 spikes | Tasks 2.1/2.2/2.3 PASS. PyO3 ↔ `grammar.Builder().posting(...)` round-trip works (returns `Posting` NamedTuple). `rust_decimal` parses 12,594 literals in `example.beancount` — 96-bit precision is enough. logos + lalrpop integrate on a `Sum + Term` toy grammar. Required `make build` in upstream first to produce `_parser*.so`; PyO3 spike needs `PYO3_PYTHON` + `PYTHONPATH` pointing at the upstream tree directly (the editable-install loader rebuilds via meson on import). Task 2.4 (indent layout) skipped per parent scope. |

## Loop rules

- Parent reads PROGRESS.md → picks the next forward step → spawns a fresh subagent (`claude`) → waits → updates PROGRESS.md → ScheduleWakeup.
- "Next forward step" for the current milestone:
  - If status=`not_started`: spawn a planning subagent (writing-plans skill → creates plan file → sets status=`planned`).
  - If status=`planned` or `in_progress`: spawn an execution subagent (reads plan → executes the next unfinished task batch → updates plan file checkboxes and PROGRESS.md status).
  - If status=`done`: advance `current_milestone` to the next one.
- Stop when `current_milestone` would advance past M8, or when `iteration >= 100`.
- If parent context gets crowded, write a recap memory before next wakeup.
