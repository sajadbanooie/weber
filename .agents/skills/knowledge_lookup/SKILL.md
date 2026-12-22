---
name: knowledge-lookup
description: Retrieve and use relevant information from the project's persistent knowledge base before performing tasks. Use whenever working on the project, investigating its architecture, modifying code, making design decisions, or when project-specific context may be relevant.
---

# Knowledge Base Lookup

## Objective

Use the project's `knowledge/` directory as a persistent source of project-specific knowledge. Consult it before making decisions or performing work, and use its contents to maintain consistency with established project knowledge.

## 1. Locate the Knowledge Base

1. Locate the project's `.agents/knowledge/` directory.
2. Read `INDEX.md` to understand the knowledge base structure and available documents.
3. Identify documents relevant to the current task.
4. Read those documents before proceeding.

If the index is missing, inspect the knowledge directory and its contents directly.

## 2. Search Relevant Knowledge

Do not rely exclusively on the index. Search the knowledge base when:

- Investigating an existing implementation.
- Working with an unfamiliar component or subsystem.
- Making architectural or design decisions.
- Debugging unexpected behavior.
- Evaluating alternative implementations.
- Encountering terminology or concepts specific to the project.

### Follow Knowledge Base References

Knowledge documents may contain links or references to other knowledge bases, including references inside `INDEX.md` files and other directory-level index files.

- Follow relevant links when exploring the knowledge base.
- Check index files in subdirectories for references to additional knowledge bases.
- Treat linked knowledge bases as extensions of the current knowledge base.
- Continue following relevant references recursively when necessary.
- Do not assume that all relevant knowledge is contained within the initially discovered `knowledge/` directory.
- Avoid exploring unrelated knowledge bases; follow references according to their relevance to the current task.

Follow references to other knowledge documents when necessary.

## 3. Apply Retrieved Knowledge

When using information from the knowledge base:

- Respect documented architectural decisions and constraints.
- Reuse established terminology, conventions, and design patterns.
- Consider previously documented experiments and their outcomes.
- Avoid repeating approaches that have already been investigated and rejected without a good reason.
- Distinguish verified facts from assumptions, hypotheses, and proposals.
- Do not assume that documentation is necessarily up to date; verify important implementation details against the source code.

## 4. Handle Missing or Conflicting Information

If the knowledge base does not contain the required information:

- Investigate the source code and relevant project files.
- Do not invent project-specific details.
- Record useful discoveries when appropriate.

If documents contradict each other:

- Identify the conflicting information.
- Prefer explicitly accepted and more recent decisions when their status is clear.
- Verify against the current implementation.
- Do not silently resolve significant architectural contradictions.

## 5. Continuous Knowledge Integration

Whenever work produces meaningful new knowledge:

- Update the appropriate existing document.
- Create a new document when the information does not fit an existing category.
- Update `INDEX.md` when adding, removing, or renaming documents.
- Preserve the reasoning behind important decisions.
- Record rejected alternatives when their rejection provides useful future guidance.
- Correct outdated information when it has been verified to be incorrect.

Do not store temporary observations, trivial implementation details, or speculative conclusions as established knowledge.

## 6. General Rules

- Knowledge lookup is part of the normal project workflow, not an optional step.
- Read only the documents relevant to the task rather than loading the entire knowledge base unnecessarily.
- Prefer existing knowledge over rediscovering established project decisions.
- Treat the knowledge base as persistent project context, not as an unquestionable source of truth.
- Never claim to have consulted a document that you have not actually read.

---

## Agent Guidelines

When working as an agent on the Weber project:

### Before Starting Work

1. **Read the philosophy** — `.agents/knowledge/philosophy.md` establishes the four core principles that guide all design decisions:
   - Native GUI Performance (native code, no JS engine)
   - Web Ecosystem Compatibility (familiar HTML/CSS workflow)
   - Extensibility and Convenience Trade-off (open to extensions, enough batteries included)
   - Cross-Platform (abstracted differences, not concrete)

2. **Check the architecture** — Identify which architectural area your work touches:
   - Crate dependencies (`crate-dependencies.md`)
   - Paint backend (`paint-backend-abstraction.md`)
   - Dirty model optimization (`dirty-model.md`)
   - Event system (`event-system.md`)
   - Testing infrastructure (`testing-infra.md`)
   - Component authoring (`component-authoring.md`)

3. **Review the spec coverage** — Know what's Done/Partial/Missing for the area you're working in (`docs/spec-coverage*.md`).

### During Work

4. **Respect architectural boundaries** — The two keep-honest boundaries:
   - `StyleEngine` trait — a different cascade could plug in without touching layout/UI/demo.
   - `PaintBackend` trait — wgpu could be replaced by vello without touching the engine.
   
5. **Follow dependency direction** — Check `crate-dependencies.md` before adding new cross-crate dependencies. The rule of thumb: foundational crates (dom, style-core) depend on nothing GPU- or window-related; `paint` is dependency-free; `ui` sits atop everything below it; `widgets` consume `ui` only; `app` is the build.rs platform.

6. **Check spec coverage** — Before implementing a new feature, consult `docs/spec-coverage.md` and the focused splits to see if the area is already Done, Partial, or Missing. If Missing, document your work there.

7. **Use the knowledge base** — Queries should consult `.agents/knowledge/` before asking for clarification or making design decisions. The knowledge base is the source of truth for established patterns and decisions.

### After Work

8. **Update documentation** — If your work produces meaningful new knowledge:
   - Update the appropriate existing document.
   - Create a new document when the information does not fit an existing category.
   - Update `INDEX.md` when adding, removing, or renaming documents.
   - Preserve the reasoning behind important decisions.
   - Record rejected alternatives when their rejection provides useful future guidance.
   - Correct outdated information when verified to be incorrect.

9. **Claim only what you've read** — Never claim to have consulted a document that you have not actually read.

### Communication

10. **Be clear and concise** — Use clear file paths when referring to files. Keep responses clear and concise, and avoid unnecessary technical jargon.

11. **Maintain consistency** — Keep changes consistent with the structure, naming, style, and patterns of the surrounding code. Treat unfamiliar files or changes as potential user work and investigate before deleting or overwriting them.

12. **Use the skills** — Leverage the available skills:
    - `knowledge-lookup` — for retrieving project-specific knowledge
    - `coq` (chain-of-queries) — for iterative reasoning on complex problems

### Plan Mode vs. Other Modes

13. **Plan mode restrictions** — When in Plan mode:
    - Do not create or update plan files unless explicitly asked; write plan files only to `/home/sajad/.opencode/plan`
    - Do not modify any other files or ask a subagent to do so
    - Remain in Plan mode until the user switches agents
    - If asked to implement changes, tell the user they need to switch agents

14. **Switching agents** — To implement changes or switch out of Plan mode, the user must explicitly request a mode switch. As an agent, I will acknowledge the mode change and adjust my behavior accordingly.

---

## Available Skills

- `knowledge-lookup` — Retrieve and use relevant information from the project's persistent knowledge base
- `coq` (chain-of-queries) — An iterative reasoning framework for solving complex tasks through successive information-seeking queries

## Quick Reference Commands

```bash
# Run knowledge lookup skill (handled automatically by the system)
# Consult knowledge base before making decisions

# Available subagents:
- explore — Fast agent for exploring codebases, searching code for keywords, answering codebase questions
- general — General-purpose agent for researching complex questions and executing multi-step tasks

# Test running commands:
cargo test -p <crate>          # Run all unit tests in a crate
cargo test -p paint-wgpu       # Run all headless GPU tests
cargo run -p demo              # Run the demo app
cargo run -p notes             # Run the Inkwell notes app

# Knowledge base structure:
.agents/knowledge/            ← Entry point
  index.md                      ← Maps all documents
  philosophy.md                 ← 4 core principles
  architecture/                 ← Architectural decisions
    crate-dependencies.md       ← Crate dependency rules
    paint-backend-abstraction.md ← PaintBackend + Scene
    dirty-model.md              ← Three-tier optimization
    event-system.md             ← Full event system
    testing-infra.md            ← Unit/headless/E2E tests
    component-authoring.md      ← .component.html + 3 backends
    crates/                     ← 17 per-crate directories
  crates/                       ← 17 workspace crates (per-crate index.md files)
  . (other docs as added)
```

---

This file serves as the agent handbook for the Weber project, combining the knowledge-lookup skill guidelines with project-specific agent protocols, mode handling, and quick references.