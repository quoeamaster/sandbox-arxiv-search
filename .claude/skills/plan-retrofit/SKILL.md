---
name: plan-retrofit
description: Create docs/plan.md for a project that is already in
  progress, covering only the remaining work. Use when the user says
  "retrofit the plan" or wants to switch an existing project to
  item-by-item PRs.
---

# Retrofit a plan onto an existing project

Do not write any code in this skill.

1. Read CLAUDE.md, any existing PRD or spec, and skim the codebase
   structure.
2. Write a "Current state" summary (5–10 lines): what exists and what
   works. Show it to the user and correct it with them.
3. Ask the user (AskUserQuestion) what is left to build, and confirm
   priorities and anything to drop.
4. If there's no docs/prd.md, create a short one from
   ~/.claude/skills/project-kickoff/templates/prd-template.md, covering
   the remaining work.
5. Break the remaining work into PR-sized items using
   ~/.claude/skills/project-kickoff/templates/plan-template.md. Save
   it to docs/plan.md and get approval.
6. If CLAUDE.md has no "Working style" section, add the one from
   ~/.claude/skills/project-kickoff/templates/claude-md-template.md.

Finish by telling the user to run /build-item with the first item ID.
