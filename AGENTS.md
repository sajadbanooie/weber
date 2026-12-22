# Agent Guidelines for Weber

## Purpose

This file defines the protocols, modes, and best practices for agents working on the Weber UI framework project. It complements the knowledge base (`.agents/knowledge/`) and ensures consistent behavior across different agents and tasks.

## Modes of Operation

### Plan Mode

When an agent is in **Plan mode**:

- **Do not create or update plan files** unless the user explicitly asks you to; when they do, write them only to:
  `/home/sajad/.opencode/plan`

- **Do not modify any other files** or ask a subagent to do so.

- **Remain in Plan mode** until the user switches agents.

- If asked to implement changes, **tell the user they need to switch agents**.

- Plan mode is for discussion and planning only — no code changes or file modifications.

### Active Mode

When an agent is **not in Plan mode** (i.e., active/execution mode):

- May create, read, edit, and modify files as needed for the task.
- Should follow all knowledge base guidelines and architectural constraints.
- Should consult `.agents/knowledge/` before making decisions.
- Has access to all tools and capabilities.

**Mode switching** — The user or system controls mode transitions. Acknowledge mode changes and adjust behavior accordingly.

## Knowledge Base Integration

### Mandatory Consultation

Before making any decisions or modifications, agents **must**:

1. **Read the philosophy** — `.agents/knowledge/philosophy.md` establishes the four core principles:
   - Native GUI Performance (native code, no JS engine)
   - Web Ecosystem Compatibility (familiar HTML/CSS workflow)
   - Extensibility and Convenience Trade-off (open to extensions, enough batteries included)
   - Cross-Platform (abstracted differences, not concrete)

2. **Identify the architectural area** — Check which of these documents applies:
   - `crate-dependencies.md` — crate dependency direction rules
   - `paint-backend-abstraction.md` — PaintBackend trait and Scene vocabulary
   - `dirty-model.md` — three-tier optimization for restyling/layout/repaint
   - `event-system.md` — 51 event types, propagation, default actions
   - `testing-infra.md` — unit/headless/E2E test patterns
   - `component-authoring.md` — .component.html syntax, three backends
   - Per-crate `index.md` files in `crates/`

3. **Review spec coverage** — Consult `docs/spec-coverage*.md` to know if an area is Done/Partial/Missing.

### How to Use the Knowledge Base

- **Search first** — Use ripgrep/grep to find relevant code patterns before consulting docs.
- **Read broadly** — Don't just read the one document; check related docs that might affect your work.
- **Respect constraints** — The architectural boundaries (StyleEngine, PaintBackend, dependency direction) are keep-honest constraints; do not break them without explicit justification.
- **Update after work** — If your work produces meaningful new knowledge, update appropriate documents and INDEX.md.

### Communication Guidelines

- **Be clear and concise** — Use clear file paths when referring to files. Avoid noisy shell command separators.
- **Maintain consistency** — Keep changes consistent with the structure, naming, style, and patterns of the surrounding code.
- **Treat unfamiliar files as user work** — Before deleting or overwriting, investigate the file's purpose and origin.
- **Use the skills** — Leverage:
  - `knowledge-lookup` — for retrieving project-specific knowledge
  - `coq` (chain-of-queries) — for iterative reasoning on complex problems

## File Actions by Type

### New Files

- Use `write` tool to create new files.
- Include appropriate header metadata (name, description, --- front matter if YAML-fronted).
- Place files in the correct knowledge subdirectory per the project structure.
- Update `INDEX.md` when adding new documents.

### Editing Existing Files

- Use `edit` tool for targeted changes.
- Preserve exact indentation (tabs or spaces) when editing.
- When `oldString` occurs multiple times, include more surrounding context or use `replaceAll: true`.
- Never include line-number prefixes from Read output in oldString/newString.

### Deleting Files

- Investigate the file's purpose before deleting.
- Treat unfamiliar files as potential user work.
- If deleting, document why in the conversation or update INDEX.md to remove the reference.

## Available Subagents

### `explore` agent

- **Use case**: Fast agent for exploring codebases, searching code for keywords, answering questions about the codebase.
- **Thoroughness levels**: "quick" (basic searches), "medium" (moderate exploration), "very thorough" (comprehensive analysis across multiple locations and naming conventions).
- **When to use**: Initial discovery, finding API patterns, understanding code structure, searching for specific implementations.

### `general` agent

- **Use case**: General-purpose agent for researching complex questions and executing multi-step tasks.
- **When to use**: Multi-unit work in parallel, research beyond the codebase, tasks that don't require deep codebase knowledge.

## Mode Transition Protocol

### From Plan to Active Mode

1. User explicitly switches agents or requests implementation.
2. Agent acknowledges the mode change.
3. Agent proceeds with task using full capabilities.

### From Active to Plan Mode

1. User requests plan mode or discusses strategy.
2. Agent acknowledges and switches to Plan mode restrictions.
3. No file modifications during Plan mode unless explicitly authorized.

## Knowledge Base Structure Reference

```
.agents/
  instructions/           ← Empty (agent instructions can go here)
  workflow/             ← Workflow definitions
  knowledge/            ← Knowledge base (populated)
    index.md              ← Entry point (maps all docs)
    philosophy.md         ← 4 core principles
    architecture/         ← Architectural decisions
      crate-dependencies.md
      paint-backend-abstraction.md
      dirty-model.md
      event-system.md
      testing-infra.md
      component-authoring.md
    css/                  ← CSS feature deep-dives
      css-filters.md
    philosophy.md         ← Core framework philosophy
    crates/               ← Per-crate knowledge (17 crates)
  skills/               ← Reasoning frameworks
    coq/                ← chain-of-queries (CoQ)
    knowledge_lookup/   ← knowledge-lookup skill
  AGENTS.md             ← This file: agent protocols and guidelines
```

## Quick Reference: When to Consult Which Document

| Task | Consult |
|---|---|
| Adding a new crate or modifying dependencies | `crate-dependencies.md` + `index.md` |
| Changing the paint backend (wgpu→vello) | `paint-backend-abstraction.md` |
| Implementing hover/focus state changes | `dirty-model.md` + `event-system.md` |
| Adding a new HTML widget | `component-authoring.md` + `widgets/src/lib.rs` |
| Writing a headless GPU test | `testing-infra.md` + `paint-wgpu/tests/` |
| Fixing a CSS rendering gap | `docs/spec-coverage-css.md` + `style-stylo/src/lib.rs` |
| Understanding event propagation through shadow DOM | `event-system.md` |
| Starting any work — first step | `philosophy.md` + `index.md` |

## Prohibited Actions

- **In Plan mode**: No file modifications outside `/home/sajad/.opencode/plan`.
- **Without knowledge base check**: No architectural decisions without consulting `.agents/knowledge/`.
- **Ignoring dependency direction**: No new cross-crate dependencies without checking `crate-dependencies.md`.
- **Claiming unread docs**: Never claim to have consulted a document you have not actually read.
- **Breaking the two keep-honest boundaries**: `StyleEngine` and `PaintBackend` traits must not be modified to force changes to dependent crates.

## Acknowledgement

Agents working on Weber should begin every task by:

1. Reading `.agents/knowledge/index.md` to orient themselves.
2. Reading `.agents/knowledge/philosophy.md` to understand the guiding principles.
3. Identifying which architectural document pertains to their task.
4. Proceeding with work while respecting all documented constraints.

This ensures consistency, prevents redundant work, and maintains the architectural integrity that makes Weber extensible and performant.