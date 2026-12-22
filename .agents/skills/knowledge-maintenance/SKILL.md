---
name: knowledge-maintenance
description: Maintain and expand the project's persistent knowledge base. Use when discovering undocumented project information, identifying knowledge gaps, developing new features, changing architecture, or completing work that introduces important project knowledge.
---

# Knowledge Base Maintenance

## Objective

Maintain a complete, organized, and interconnected knowledge base that accurately represents the project's architecture, implementation, concepts, features, constraints, and design decisions.

The knowledge base must evolve alongside the project.

The agent is responsible for identifying missing knowledge, creating appropriate documentation, and keeping existing documents consistent with the actual implementation.

## 1. Identify Knowledge Gaps

During project investigation and development, continuously evaluate whether the knowledge base contains sufficient information about the relevant parts of the project.

Create or update knowledge documents when:

- Important project information is missing.
- An existing implementation is not adequately documented.
- A concept or subsystem is difficult to understand without undocumented context.
- An architectural decision or its rationale is missing.
- A dependency or interaction between components is undocumented.
- An existing document is outdated or contradicts the implementation.
- A discovery reveals information that would be useful in future tasks.

Do not assume that the absence of documentation means the information is unimportant.

## 2. Document New Features

When developing a new feature, determine whether it requires a knowledge document.

Create documentation when the feature introduces meaningful:

- Functionality or behavior.
- Architecture or components.
- Internal mechanisms or algorithms.
- APIs or interfaces.
- Dependencies or integration points.
- Configuration options.
- Constraints or limitations.
- Design decisions or trade-offs.

Documentation should explain the feature sufficiently for another agent to understand, maintain, modify, and extend it without having to rediscover its underlying design.

### Required Documentation Content

Depending on the feature, document:

1. **Overview:** What the feature does and why it exists.
2. **Architecture:** Its components and their responsibilities.
3. **Design:** Important design choices and their rationale.
4. **Implementation:** How the feature works internally.
5. **Interfaces:** Relevant APIs, inputs, outputs, and interactions.
6. **Dependencies:** Relationships with other components and subsystems.
7. **Constraints:** Limitations, assumptions, and requirements.
8. **Extension points:** How the feature can be modified or extended.

Include only applicable sections. Avoid unnecessary documentation.

## 3. Choose the Appropriate Location

Before creating a document:

1. Examine the existing knowledge base structure.
2. Identify the most appropriate category and location.
3. Search for existing documents covering the same subject.
4. Extend an existing document if the new information belongs there.
5. Create a new document when the information represents a distinct subject.

Do not create duplicate documents or introduce unnecessary organizational complexity.

## 4. Maintain Knowledge Relationships

The knowledge base may contain multiple interconnected knowledge bases.

When creating or updating documents:

- Identify related existing documents.
- Add references to relevant documents.
- Reference related concepts, components, and architectural decisions.
- Update index files to expose the new information.
- Preserve existing relationships and references.
- Check whether other knowledge bases should reference the new document.

Links may exist at any level, including root indexes, subdirectory indexes, and individual knowledge documents.

Treat indexes as navigation structures, not merely lists of files.

## 5. Maintain Index Files

Whenever a knowledge document is created, moved, renamed, or removed:

1. Update the appropriate directory-level `INDEX.md`.
2. Update parent indexes when necessary.
3. Add a concise description of the document.
4. Include relevant cross-references to other knowledge bases.
5. Ensure all links resolve to existing documents.

Do not leave newly created documents undiscoverable.

## 6. Preserve Knowledge Quality

Follow these principles:

- Document verified information rather than speculation.
- Clearly distinguish facts, assumptions, hypotheses, and proposals.
- Preserve the reasoning behind important decisions.
- Record rejected approaches when their rejection provides useful future context.
- Prefer updating existing documentation over duplicating information.
- Keep documentation consistent with the actual source code.
- Do not silently rewrite historical architectural decisions.
- Remove obsolete information only when its status has been established.

If information cannot be verified, explicitly identify it as uncertain.

## 7. Knowledge Gap Resolution

When information is missing:

1. Identify precisely what is unknown.
2. Investigate the source code, configuration, tests, and relevant project files.
3. Consult related knowledge documents and follow their references.
4. Establish the missing information using available evidence.
5. Create or update the appropriate knowledge document.
6. Update relevant indexes and references.
7. Verify that the resulting documentation is consistent with the implementation.

If the information cannot be established, document the unresolved question only when it is important for future work. Never fabricate an answer to fill a knowledge gap.

## 8. When to Create a New Document

A new document is appropriate when:

- A new subsystem or major component is introduced.
- A feature has sufficiently complex internal behavior.
- A new architectural concept is established.
- A distinct topic deserves independent navigation and maintenance.
- Existing documents would become unnecessarily large or difficult to navigate.

Otherwise, update the most relevant existing document.

## 9. Completion Verification

Before considering knowledge maintenance complete, verify:

- The document exists in the appropriate location.
- Its contents reflect verified project information.
- It does not duplicate existing documentation.
- Relevant cross-references are present.
- Directory and parent indexes have been updated.
- All newly introduced links resolve correctly.
- Existing documentation has not been made inconsistent.

## Mandatory Rules

- Knowledge maintenance is part of meaningful project development.
- Missing important knowledge must be investigated and documented.
- New features must be evaluated for documentation requirements.
- New documents must be discoverable through the index hierarchy.
- Relevant relationships between knowledge bases must be preserved.
- Never create documentation merely to satisfy a quota.
- Never claim that documentation was updated unless the changes were actually made.
