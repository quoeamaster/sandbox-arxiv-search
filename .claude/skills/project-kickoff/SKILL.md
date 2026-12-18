---
name: project-kickoff
description: Start a brand-new project by interviewing the user, then
  writing a PRD and a PR-sized item plan. Use when the user says
  "new project", "kickoff", or "let's start a project".
---

# Project kickoff

Do not write any code in this skill. Interview first, then document.

## Phase 1: Interview (one topic at a time)
Use the AskUserQuestion tool. Ask in rounds, wait for answers before
moving on, and offer sensible options with a recommended default:

1. Basics: project name, one-sentence purpose, who uses it
2. Use cases: the 3–5 main things a user does
3. Stack: backend language/framework, frontend, database, hosting
   (suggest options that fit the use cases)
4. Constraints: deadline, must-use services, auth, scale
5. Scope: what is explicitly NOT in version 1

After each round, summarize what you heard in 2–3 lines.
Ask follow-ups only where answers are vague or conflict.

## Phase 2: PRD
Fill templates/prd-template.md with the answers and save to
docs/prd/backend/overview.md OR docs/prd/frontend/overview.md depending if the prd is for backend or frontend. Show it to the user and revise until they approve.

## Phase 3: Item plan
Break the PRD into PR-sized items using templates/plan-template.md
(rules: ~3–5 files each, app works after each merge, first item is
a thin end-to-end slice, every item has Out of scope).
Save to docs/plan.md and get approval.

<!-- ## Phase 4: Repo setup
Copy templates/claude-md-template.md to CLAUDE.md, fill in the
test and lint commands for the chosen stack.
-->

Finish by telling the user to run /build-item with the first item ID.
