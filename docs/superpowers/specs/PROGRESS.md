# Roadmap progress

Tracks the autonomous porting loop. Each iteration reads this file, makes forward progress, and updates it. Stop conditions: all milestones `done`, or `iteration` ≥ 100.

```yaml
iteration: 1
last_update: 2026-05-12
current_milestone: M1
stop: false
stop_reason: ""
```

## Milestones

Each milestone has three states: `not_started`, `planned` (a plan file exists), `in_progress` (subagent has started executing the plan), `done` (definition-of-done met).

- [ ] **M1 — `_parser.so` drop-in**
  - status: `planned`
  - plan: `docs/superpowers/plans/2026-05-12-M1-parser-drop-in-plan.md`
  - notes: 9 task groups (Bootstrap, De-risk spikes, Lexer, Layout, Builder trait, Grammar, PyO3 facade, Error recovery, Verification). Deferred items flagged in plan: parser microbenchmark, lex() output parity, hashsrc compat, UTF-8 accounts, streaming I/O.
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

## Loop rules

- Parent reads PROGRESS.md → picks the next forward step → spawns a fresh subagent (`claude`) → waits → updates PROGRESS.md → ScheduleWakeup.
- "Next forward step" for the current milestone:
  - If status=`not_started`: spawn a planning subagent (writing-plans skill → creates plan file → sets status=`planned`).
  - If status=`planned` or `in_progress`: spawn an execution subagent (reads plan → executes the next unfinished task batch → updates plan file checkboxes and PROGRESS.md status).
  - If status=`done`: advance `current_milestone` to the next one.
- Stop when `current_milestone` would advance past M8, or when `iteration >= 100`.
- If parent context gets crowded, write a recap memory before next wakeup.
