# accordance-rs

Rust rebuild of Accordance; `../accordance` (TypeScript) is the behavioral
reference.

- **Read `docs/PLAN.md` first**, and check that its in-progress step actually
  took effect. **Follow `AGENTS.md`.**
- **Update `docs/PLAN.md` in the same change** as any decision, scope change,
  answered question or finished step, with a status-log line. "Immediate next
  steps" must always say what is in progress, what partly happened, and what
  is next: a session can end at any moment.
- One home per fact: acceptance checks in `CHECKLIST.md`, defects in
  `CLEANUP.md`, measurements and evidence in `docs/PLAN-NOTES.md` (linked
  from the plan). Keep PLAN.md short with at most six status-log entries;
  move older ones to PLAN-NOTES "Earlier status". History lives in git.
- Run `python3 tools/docs/check_links.py` after moving or renaming a section.
- Don't read `docs/archive/` unless the task needs history.
