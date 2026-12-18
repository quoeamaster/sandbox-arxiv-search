---
name: documentation-template
description: Writes how-to / setup / workflow documentation in docs/ using the project's standard four-section structure (Aim / Goal, Plan, Resources, Scripts / Commands). Use when asked to create, write, or update a document, guide, runbook, or README that explains how to set up, build, run, or operate something in this repo.
---

# Documentation Template

Every how-to document in this repo uses the same four sections, in this order. A filled-in example is `docs/sandbox-setup.md`; the blank skeleton is [template.md](templates/template.md).

> **Action points only.** Write every section as bullets, numbered steps, tables or command blocks. Each bullet is something to do, to decide or to run. No background paragraphs. This applies to new docs, and to any section you add or update in an existing doc. Don't trim untouched sections retroactively.

> **Never touch `docs/thoughts-*.md`.** They're the user's own notes: don't edit, trim or convert them.

## Workflow

1. **Gather sources first.** Read every file the topic depends on (config files, Dockerfiles, scripts, `compose.yml`, existing notes in `docs/`). Don't document from memory.
2. **Fill in the gaps by asking.** If the aim, audience, or a step is unclear, ask the user before writing.
3. **Copy [template.md](templates/template.md)** to `docs/<topic-kebab-case>.md` and fill in each section.
4. **Cross-check.** Every file path, command, port, and volume named in the doc must match the real files. Use the real file names (for example `compose.yml`, not `compose.yaml`).
5. **Report back** with the file path, a summary of each section, and anything you noticed in the sources that looks wrong or risky.

## Section rules

### Header (before section 1)
- `# <Topic title>`, then a one-line summary of what the doc covers.
- A **Supporting files** table: `| File | Purpose |` listing each source file the doc is based on.

### 1. Aim / Goal
- State the outcome in 1–3 bullets: what the reader ends up with and why it matters.
- If there is a boundary, constraint or security property, make it explicit, ideally as a table (for example what is and isn't accessible).
- Add a `> Note:` for any caveat the reader must not miss.

### 2. Plan
- Numbered steps: `### Step 0: Prerequisites`, `### Step 1: ...`, and so on.
- Each step is bullets: the action first, then the reason in a few words (key decisions, trade-offs).
- Don't paste full file contents here. Link to the matching subsection in **Resources** instead, e.g. `[Resources § 3.1](#31-...)`.
- Finish with a **Verify** step: commands plus their expected output as inline comments (`# → expected`).

### 3. Resources
- One subsection per file: `### 3.N \`path/to/file\``.
- **Link to the real file. Never paste the whole file:** copies drift out of sync.
- Quote only the key lines a step depends on, in a fenced block with the correct language tag (`dockerfile`, `yaml`, `dotenv`, `bash`, `json`, ...).
- **Never include real secrets, tokens, or machine-specific paths.** Replace them with placeholders like `/absolute/path/to/...` or `<your-token>`.

### 4. Scripts / Commands
- Open with one line saying where commands run (host or container, which directory).
- Group by task: `### 4.N <task>` (build, start, attach, detach, inspect, shut down, clean up, ...).
- For each command: a fenced `bash` block with **one comment per command**: what it does, plus any side effect or data loss.
- If two commands look similar but behave differently (e.g. `down` vs `down -v`), give each its own subsection and spell out the difference.
- For key presses (e.g. tmux detach), use bold key names instead of a code block.

## Style

- Separate the four sections with `---`.
- Number the sections `## 1.` through `## 4.` so anchor links stay stable.
- Use tables for mappings (file → purpose, host → container, port → service).
- Action points only: no paragraphs. Only describe what the source files actually do.
