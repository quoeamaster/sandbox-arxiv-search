# <Topic Title>

<One-line summary: what this document covers and for which part of the project.>

Supporting files:

| File | Purpose |
|------|---------|
| `<path/to/file>` | <what it defines / does> |

---

## 1. Aim / Goal

- <outcome: what the reader ends up with>
- <why it matters>

<Optional boundary / constraint table:>

| <Thing> | <Value> | <Access / Limit> | Why |
|---------|---------|------------------|-----|
| | | | |

> Note: <caveat the reader must not miss>

---

## 2. Plan

### Step 0: Prerequisites

- <tool / version / resource needed>

### Step 1: <Action>

- <action> (key lines in [Resources § 3.1](#31-pathtofile))
- <reason or decision, a few words>

### Step N: Verify

```bash
<command>        # → <expected output>
```

---

## 3. Resources

### 3.1 `<path/to/file>`

- Real file: [`<path/to/file>`](<relative/link/to/file>). Never paste the whole file.
- Key lines:

```<language>
<only the lines a step depends on, secrets replaced with placeholders>
```

---

## 4. Scripts / Commands

All commands are run **<on the host / inside the container>**, from <directory>, unless stated otherwise.

### 4.1 <Task>

```bash
<command>        # <what it does; any side effect or data loss>
```
