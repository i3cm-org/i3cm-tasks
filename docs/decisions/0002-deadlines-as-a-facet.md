# 0002 — Weighted deadlines are a facet of the task, with the task's due date

- Status: accepted
- Date: 2026-11-26

## Context

Every task may have a due date. Some dates carry weight: a period for an appeal, a notice period, a
warranty claim. They need a direction (does it run against us or for us), an advance reminder, the
consequence of missing it and its basis, and they belong in a deadline book. Such a deadline is still
work someone must do, with responsibility, status and subtasks.

## Decision

1. `due` is an attribute of every task.
2. A weighted deadline is a separate type `tasks:Deadline` that requires `tasks:Task`: an object
   carries it as a facet in addition to the task. Its date is the task's `due`; it adds `direction`
   (`against_us`, `for_us`), `reminderAt`, `effect` and `basis`.
3. A deadline is completed, assigned and escalated as the task it is. The deadline book and the
   advance-reminder view enter at `tasks:Deadline` and read the task's attributes through the facet.

## Alternatives considered

- **A deadline as an object of its own linked to a task:** two objects with two dates and two
  statuses that can drift apart, and a second set of rights.
- **Deadline attributes directly on every task:** most tasks would carry empty deadline fields, and
  "is this a deadline" would be a convention instead of a type.

## Consequences

The deadline book is a view over one type, and rights can name deadlines separately. A task can be
turned into a deadline later, or stop being one, without losing its identity. Whether a new task may
carry a deadline can only be asked once the task exists, which shapes how series create their next
occurrence ([0006](0006-series-run-as-their-owner.md)).
