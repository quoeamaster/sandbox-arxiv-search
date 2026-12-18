---
name: build-item
description: Build exactly one item from docs/plan.md as a single small PR.
  Use when the user runs /build-item <ID> or says "build item N" or
  "next item".
argument-hint: <item-number>
---

# Build one item

The item to build is: $ARGUMENTS

If no item number was given, find the first unchecked item in
docs/plan.md whose dependencies are all done, tell the user which one
it is, and confirm before continuing.

## Phase 0: Preflight
1. Read CLAUDE.md and (docs/prd/backend/overview.md OR docs/prd/frontend/overview.md) depending if the prd is for backend or frontend for the sections this item touches.
2. Check that every item listed under "Depends on" is marked done.
   If one isn't, stop and tell the user.
3. Check git status. If there are uncommitted changes, stop and ask.
4. Create a LOCAL branch (not remote branch as all git operations should be done manually EXCEPTION for local branch creation): `item-<ID>-<short-slug>`.

## Phase 1: Plan (wait for approval)
Read the existing code relevant to this item, then present:
- Files to create or change, with one line on what changes in each
- Tests you will add, mapped to the item's acceptance criteria
- Any assumptions or open questions

If the plan touches more than ~5 files, propose splitting the item
into smaller items instead, and update docs/plan.md if the user
agrees.

Do not write any code until the user approves the plan.

## Phase 2: Build
1. Write the tests first, one or more per acceptance criterion.
2. Write the code to make them pass.
3. Run the test and lint commands from CLAUDE.md. Fix failures until
   both are clean.
4. Stay inside this item's scope. Do not touch anything listed under
   "Out of scope". If you notice something else that should change,
   write it down for the summary instead of doing it.

## Phase 3: Wrap up
1. Go through each acceptance criterion and state how it is met
   (test name, or how to check it by hand).
2. Commit with message: `item <ID>: <title>`.
3. Update docs/plan.md:
   - Tick this item: `- [x]`
   - Add a one-line note under "Progress log"
4. Give the user:
   - A 3–5 line summary of the change
   - A suggested PR title and description
   - Things noticed but not done (proposed as new items or changes
     to later items; don't add them to the plan without approval)
5. Remind the user to review, merge, and start the next item in a
   fresh session.
