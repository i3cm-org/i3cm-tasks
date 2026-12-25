# 0001 — To-dos and tasks are one type; projects, checklists and series are structure

- Status: accepted
- Date: 2026-11-26

## Context

Task tools distinguish to-dos, tasks, projects, checklists and recurring tasks, often as separate
object kinds. In practice the same item moves between these roles: a to-do gets subtasks and becomes a
project, a one-off task turns out to recur. Other modules (projects, mail, documents) need one thing to
point at when they create work, and agents need one type to read and write.

## Decision

1. There is one type `tasks:Task` for to-dos and tasks alike, with subject, description, status,
   responsibility (`assignees`), dates and related objects (`concerns`).
2. A project is a task with subtasks; a checklist is the ordered list of a task's subtasks. Subtasks
   point to their task with `parent`, a part-of reference: they live in the room of their task and are
   deleted with it. *(Refined in [0015](0015-closed-trees-freeze-and-templates-dissolve.md): they are
   also frozen with it, a whole tree 30 days after all of it was closed, never on their own.)*
3. A series is a task with a recurrence rule that later produces its occurrences
   ([0005](0005-series-advance-on-completion.md)).
4. Responsibility goes to any carrier: a person account, a group or an agent account.
5. Personal-productivity extras (tags, contexts, suggestions) are not part of this mandatory module;
   they belong in an optional module.

## Alternatives considered

- **Separate types for to-do, task, project and checklist:** an item changing its role would have to
  be converted into another object, losing its identity and history; every view and every other
  module would have to handle several types.
- **A `kind` attribute:** it would duplicate what the structure already says (has subtasks, has a
  rule) and could contradict it.

## Consequences

Views are filters over the one type ("Projects" are top-level tasks with subtasks). Other modules
depend on a single type (`@i3cm/tasks` exports it). Rights on tasks cover every role at once; a module
that needs a different lifecycle for its work items builds its own type and links tasks to it.
