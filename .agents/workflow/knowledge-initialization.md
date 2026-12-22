---
name: knowledge-initialization
description: Mandatory workflow for loading project instructions and adaptively retrieving relevant project knowledge using a Chain of Queries.
---

# Knowledge Initialization Workflow

## Objective

Establish the necessary project context before performing any task.

The agent must read project instructions, discover available knowledge bases, and use an adaptive Chain of Queries to retrieve relevant knowledge.

Knowledge retrieval is an iterative process. Each discovery should influence the next query, allowing the agent to progressively build an understanding of the project and identify information that was not apparent from the original task.

## Phase 1: Load Project Instructions

1. Locate and read the root `AGENTS.md` file.
2. Identify any additional instructions referenced by it.
3. Read all applicable instructions before proceeding.
4. Identify the project's conventions, constraints, and requirements.
5. Locate the knowledge initialization workflow and follow it.

Do not begin implementation or investigation before completing this phase.

## Phase 2: Discover the Knowledge Base

1. Locate the project's `.agents/knowledge/` directory.
2. Read its root `INDEX.md` in its entirety.
3. Examine the index to understand:
   - Available knowledge documents.
   - Knowledge categories and their organization.
   - Relationships between documents.
   - Links to other knowledge bases.
   - References to additional indexes.

The index is the entry point, not necessarily the complete knowledge base.

## Phase 3: Adaptive Knowledge Retrieval (Chain of Queries)

### 3.1 Initialize the Query

Construct an initial query from the current task.

The query should identify:
- The primary subject of the task.
- Relevant components, concepts, or subsystems.
- Expected outcomes.
- Potential dependencies and constraints.

Use this query to identify relevant knowledge documents and references in the available indexes.

### 3.2 Retrieve and Analyze

For each retrieved document:

1. Read its contents.
2. Extract relevant facts, concepts, decisions, constraints, and relationships.
3. Identify concepts that require additional explanation.
4. Identify references to other documents and knowledge bases.
5. Identify missing information that could affect the task.

Do not treat each document as an isolated source. Consider how its contents relate to previously retrieved knowledge.

### 3.3 Generate the Next Query

After analyzing the retrieved information, formulate the next query based on the current understanding.

The next query should target information that:

- Clarifies an unfamiliar concept.
- Explains a discovered dependency.
- Provides context for an architectural decision.
- Describes a related subsystem.
- Resolves an ambiguity or contradiction.
- Explains the rationale behind an implementation.
- Identifies constraints that were not apparent in the original task.
- Follows a relevant reference to another knowledge base.

The next query must be informed by the results of previous queries rather than simply repeating the original task description.

### 3.4 Iterate

Repeat the retrieval and query-generation process:

1. Generate a query based on current knowledge.
2. Search available indexes and documents.
3. Retrieve relevant information.
4. Update the current understanding.
5. Identify remaining knowledge gaps.
6. Generate the next query.

Continue until the relevant knowledge has been sufficiently explored.

### 3.5 Follow Knowledge Base References

Knowledge bases may be interconnected.

References can appear in:
- Knowledge documents.
- Root index files.
- Subdirectory index files.
- Other knowledge bases.
- Documents referenced by other documents.

When a relevant reference is discovered:

1. Open the referenced document or index.
2. Analyze its contents.
3. Identify additional relevant references.
4. Generate new queries based on the newly discovered information.
5. Continue retrieval recursively when useful.

Never assume that a knowledge base is self-contained or that all relevant information is available from its root index.

Maintain a record of examined documents to avoid redundant retrieval and circular references.

## Phase 4: Evaluate Retrieval Completeness

Before proceeding, evaluate whether the retrieved knowledge is sufficient.

Consider:

- Have the relevant architectural concepts been understood?
- Have important dependencies been identified?
- Have relevant decisions and their rationales been retrieved?
- Have applicable constraints been identified?
- Are there unresolved ambiguities?
- Are there references that could materially change the understanding of the task?
- Is there conflicting or potentially outdated information?

If important gaps remain, generate additional queries and continue retrieval.

Do not continue searching indefinitely. Stop when additional retrieval is unlikely to materially improve the understanding required for the task.

## Phase 5: Build Task Context

Consolidate the retrieved information into a coherent understanding.

Identify:
- Established facts.
- Architectural decisions.
- Design rationales.
- Implementation conventions.
- Dependencies and constraints.
- Unresolved questions.
- Relevant historical discoveries.

Distinguish verified facts from assumptions, hypotheses, and proposals.

Use the knowledge base as project context, but verify important implementation details against the actual source code.

## Phase 6: Perform the Task

Proceed with the requested task using the established project context.

During execution:

- Refer back to relevant knowledge documents when necessary.
- Generate additional queries if new concepts or dependencies are discovered.
- Follow established architectural decisions unless explicitly reconsidering them.
- Investigate contradictions rather than making unsupported assumptions.
- Avoid repeating previously rejected approaches without justification.

Knowledge retrieval is not restricted to initialization. New discoveries during execution may trigger another retrieval cycle.

## Phase 7: Update Project Knowledge

After completing meaningful work:

1. Determine whether the task produced new project knowledge.
2. Update existing documents when appropriate.
3. Create new documents when necessary.
4. Update relevant index files to include new documents and references.
5. Preserve links between related knowledge bases.
6. Ensure documentation reflects verified information rather than speculation.
7. Record important discoveries, decisions, and rejected approaches.

Do not create unnecessary documentation for trivial or temporary observations.

## Mandatory Execution Rules

- Phases 1–5 must be completed before starting the task.
- Never skip reading `AGENTS.md` or the root knowledge index.
- Use an adaptive Chain of Queries rather than relying exclusively on the original task description.
- Each subsequent query must be informed by previously retrieved knowledge.
- Follow relevant references recursively, including references inside other index files.
- Avoid redundant retrieval and circular references.
- Continue retrieval when new information reveals relevant knowledge gaps.
- Stop when sufficient task context has been established.
- Knowledge maintenance is part of completing meaningful work, not a separate optional activity.
