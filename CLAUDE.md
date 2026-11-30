# accordance-rs

Rust rebuild of Accordance. The reference implementation is `../accordance`.

**Read `docs/PLAN.md` before starting any work.** It holds the goal, decisions, current
phase, scope and risks.

**Follow `AGENTS.md` for project-wide performance, portability, build-efficiency, and
resumability guidelines.** Keep changing status and detailed technical findings in
`docs/PLAN.md`, not in `AGENTS.md`.

**Keep `docs/PLAN.md` current.** Any change that makes a decision, changes scope, starts or
finishes a phase, or answers an open question must update the plan in the same change and
add a line to its status log. See the "Keeping this plan current" section there.

**Keep "Immediate next steps" in `docs/PLAN.md` current after every completed step.**
A session can end at any moment (usage limits, crashes), so the list must always say what
is in progress, what partly happened, and what to do next. Start each session by reading
it and checking whether the in-progress step actually took effect.
