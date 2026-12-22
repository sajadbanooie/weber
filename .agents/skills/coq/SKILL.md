---
name: chain-of-queries
description: An iterative reasoning framework that selects successive information-seeking queries to progressively reduce uncertainty and solve complex tasks.
---

# Chain of Queries (CoQ)

## 1. Purpose

Chain of Queries is an iterative reasoning framework designed to solve complex problems through successive information-seeking operations.

Instead of attempting to solve an entire problem in a single reasoning pass, the system repeatedly determines:

**What should I do next?**

The answer determines the next query, retrieval operation, or reasoning operation. Its result modifies the shared context, which is then used to determine the next operation.

The process continues until the Executive determines that sufficient information has been obtained and a final answer can be produced.

The fundamental cycle is:

1. Observe the current context.
2. Determine what information is missing.
3. Select the next query or operation.
4. Execute the operation.
5. Incorporate its result into the shared context.
6. Repeat.

## 2. Core principles

### 2.1 Iterative information acquisition

A query is not necessarily a question that needs an immediate answer. It can be an instruction to retrieve, investigate, identify, or examine a particular aspect of the problem.

Each query should direct attention toward information that can improve the system's understanding of the task.

### 2.2 Context modification

The result of each operation becomes part of the context.

Consequently, subsequent queries are conditioned on all previously acquired information.

The system does not need to predict the entire sequence of queries in advance. It discovers the sequence iteratively.

### 2.3 Uncertainty reduction

The objective is to progressively reduce uncertainty about the task.

A useful query should target an unresolved aspect of the problem, distinguish between competing explanations, or provide information necessary for subsequent reasoning.

### 2.4 Freedom of reasoning

CoQ guides information acquisition rather than prescribing every reasoning step.

The underlying reasoning model remains free to interpret information, establish relationships, formulate hypotheses, and develop solutions.

CoQ controls the direction of information acquisition, not the entirety of the reasoning process.

---

## 3. Architecture

The architecture consists of the following components:

### 3.1 Executive

The Executive is the central controller of the system.

Its responsibilities are:

- Interpret the current task and shared context.
- Decide which operation should happen next.
- Activate the appropriate module.
- Control continuation and termination.
- Produce the final answer when sufficient information has been obtained.

The Executive combines the responsibilities of a master controller and a reasoning module.

It is the only component responsible for deciding whether the process should continue or terminate.

### 3.2 Query Module

The Query Module generates information-seeking queries.

Its responsibilities are deliberately restricted:

- Receive activation instructions from the Executive.
- Examine the available context.
- Generate exactly one next query.
- Return that query to the Executive.

The Query Module must not:

- Solve the original problem.
- Decide whether the query is useful.
- Decide whether more queries are necessary.
- Terminate the process.
- Generate multiple alternative queries.

It only determines the next query when instructed.

This separation allows query generation to remain a distinct operation rather than merging query generation, reasoning, and termination into a single uncontrolled process.

### 3.3 Memory and Associative Retriever

The memory system provides access to previously acquired information.

The associative retriever locates relevant information based on the current query and context.

Retrieval should support hierarchical organization:

- Identify the relevant information category.
- Navigate toward the appropriate region of memory.
- Retrieve the relevant information.
- Return the result to the shared context.

The hierarchical structure separates two distinct questions:

1. What information should be retrieved?
2. Where can that information be found?

The hierarchy may be represented as a tree or a more general graph.

### 3.4 Information Module

The Information Module executes information acquisition operations.

Depending on the available environment, this may involve:

- External information retrieval.
- Database queries.
- Document retrieval.
- Tool execution.
- Targeted investigation.

The module returns acquired information without assuming responsibility for the overall reasoning process.

### 3.5 Shared System Log

All modules operate using a shared system log.

The log maintains the history of the process, including:

- Original task.
- Generated queries.
- Retrieved information.
- Reasoning results.
- Executed operations.
- Current task state.

Every operation should update the shared log so that subsequent operations can access the complete relevant context.

---

## 4. Operation protocol

The Executive controls the system using five primary operations.

| Operation | Responsibility |
|---|---|
| QUERY | Activate the Query Module to generate one query. |
| RETRIEVE | Retrieve relevant information from memory. |
| INFORMATION | Execute an information-acquisition operation. |
| REASON | Analyze the current information and update the task state. |
| HALT | Terminate the iterative process and produce the final answer. |

Only the Executive determines which operation is executed next.

### Execution cycle

The general execution procedure is:

1. Initialize the task and system log.
2. Initialize the task context.
3. Invoke the Executive.
4. Receive its selected operation.
5. Dispatch the operation to the corresponding module.
6. Execute the operation.
7. Append the result to the system log.
8. Update the shared context.
9. Invoke the Executive again.
10. Continue until HALT is issued.

The process can be represented as:

**Task → Executive → Operation → Result → System Log → Executive**

The Executive can alternate between querying, retrieving, acquiring information, and reasoning as necessary.

---

## 5. Query generation

Query generation is the central mechanism of CoQ.

A query should be selected based on the current context rather than generated from the original task alone.

For example, consider a problem involving a game interaction:

Initial task:
Determine why a particular ability interaction occurs.

Possible sequence:

1. Identify the interaction.
2. Retrieve the relevant ability mechanics.
3. Investigate the interruption conditions.
4. Determine the effective radius.
5. Examine which characters can exploit the interaction.
6. Evaluate the resulting hypothesis against the available evidence.

The important characteristic is that each query depends on information obtained from preceding operations.

The sequence is therefore dynamic, not predetermined.

A query should be sufficiently specific to direct information acquisition without unnecessarily constraining the reasoning model.

---

## 6. Hierarchical attention and navigation

CoQ can be extended with hierarchical attention.

Rather than searching the entire information space uniformly, the system can progressively narrow its attention.

At a high level, the system identifies the relevant subject or information category.

At lower levels, it identifies increasingly specific information.

This creates a hierarchical navigation process:

**Task → Subject → Concept → Relation → Specific Information**

The hierarchy is not necessarily a strict tree. Associative relationships may connect different branches, allowing the system to navigate between related concepts.

The query determines the direction of attention, while the associative retriever determines where relevant information is located.

This separation is important because selecting relevant information and locating that information are different problems.

---

## 7. Termination

Termination is exclusively controlled by the Executive.

The system should terminate when the available information is sufficient to produce a reliable answer or when further operations are no longer justified.

The Executive should consider:

- Whether the original task has been resolved.
- Whether important uncertainties remain.
- Whether competing hypotheses have been sufficiently examined.
- Whether additional information is likely to change the result.
- Whether the expected benefit of another operation justifies its computational cost.

The Query Module must never make this decision.

---

## 8. Operational guidelines

When using CoQ:

1. Do not attempt to anticipate the entire query sequence.
2. Always condition the next operation on the updated context.
3. Prefer queries that resolve specific uncertainties.
4. Preserve previously acquired information in the shared log.
5. Distinguish information retrieval from reasoning.
6. Avoid redundant queries unless they serve verification.
7. Allow associative navigation between related concepts.
8. Keep query generation separate from execution and termination.
9. Let the Executive control the computational budget.
10. Produce the final answer only after the Executive issues HALT.

---

## 9. Research extensions

The following extensions are compatible with the architecture.

### Hierarchical instruction generation

Instructions can themselves be generated recursively.

A high-level instruction can be decomposed into more specific instructions, which can subsequently generate their own sub-instructions.

This allows the system to construct a hierarchy of information-seeking objectives.

### Associative memory

The retriever can use associative relationships rather than relying exclusively on sequential or keyword-based retrieval.

This can allow the system to discover relevant information that is not explicitly mentioned in the current query.

### Adaptive attention

The attention hierarchy can dynamically change according to the current task and acquired information.

The system can expand its search when uncertainty remains high and narrow its attention when a promising direction has been identified.

### Alpha Trion

Alpha Trion is a potential research component for generating environments with hidden rules and structured relationships.

These environments can be used to evaluate whether CoQ can discover underlying rules through successive queries.

Possible evaluation scenarios include:

- Hidden-rule discovery.
- Counterfactual reasoning.
- Novel combinations of previously encountered concepts.
- Distractor resistance.
- Temporal relationships.
- Hierarchical dependencies.
- Generalization to unfamiliar environments.

---

## 10. Evaluation

CoQ should be evaluated not only by its final answer accuracy but also by its information-acquisition efficiency.

Suggested metrics:

| Metric | Purpose |
|---|---|
| Accuracy | Correctness of the final result. |
| Query count | Number of information-seeking operations. |
| Reasoning steps | Number of reasoning operations. |
| Token consumption | Language-model computational cost. |
| Latency | Total execution time. |
| Retrieval efficiency | Relevance of retrieved information. |
| Active nodes | Number of activated attention or retrieval nodes. |
| Tool calls | Number of external operations. |
| Generalization | Performance on unfamiliar tasks. |

A successful CoQ implementation should improve the quality of solutions while controlling computational expenditure.

---

## 11. Fundamental distinction

Chain of Queries is not simply a sequence of questions.

It is a control architecture for iterative information acquisition.

Its defining characteristic is the separation of:

- Deciding what to investigate.
- Generating the next query.
- Locating relevant information.
- Acquiring information.
- Reasoning over acquired information.
- Deciding when to stop.

The system progressively constructs the information needed to solve a problem rather than attempting to obtain all relevant information in a single operation.

**The next query is determined by the state produced by the previous operations.**
