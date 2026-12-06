# 0011 — Escalation and series under rooms: a cost budget, skipping and a room choice (planned)

- Status: proposed
- Date: 2026-12-06

Planned (in progress) for the kernel 0.12 line; not part of the current releases. It depends on
[0010](0010-assignee-access-through-trays.md); points marked open refer to its
[open questions](0010-assignee-access-through-trays.md#open-questions).

## Context

Under the kernel 0.12 an escalation also places the task, and its subtasks, in the rooms of each new
target, so the work of one escalation varies widely. One escalation run is one order: a single refusal
undoes the whole run. Tasks may lie in several rooms, some of them tray rooms, and they may be frozen
by a profile of another module; a frozen task cannot be changed or receive new subtasks.

## Decision

1. `escalate` counts a cost budget per run instead of a fixed number of tasks: one unit for the task,
   plus, for each target not yet responsible, one unit and one per subtask placed with it, plus a
   higher cost when the target has no tray yet. The limits are provisional until the kernel's
   measurements are in.
2. Before writing, `escalate` skips tasks it may not write, tasks that are gone or too large for one
   run, and frozen tasks. It reports them as `skipped` with a reason, and reports `truncated` when it
   stopped looking at candidates. Skipped tasks do not count against the budget. Under the proposed
   freeze handling the candidate filter already leaves frozen tasks out, so the reason `frozen` only
   covers tasks frozen between the query and the order; the freeze handling itself is open (question b
   of 0010).
3. An escalation that no longer fits the budget is not written at all, not even part of its links: no
   half-written order. An unforeseeable refusal (a lock, a task frozen in between) ends the run with the
   error; nothing is escalated and the next run tries again.
4. The next occurrence of a series is created in a room chosen from the rooms of the completed task
   in which the acting identity may create tasks: tray rooms are excluded; otherwise the first
   remaining room; otherwise the module room `tasks`, if the acting identity may create there;
   otherwise there is no room, and `complete`, `onDone` and `adoptSeries` leave the next occurrence
   pending while `advance` answers with an error. This room choice is open (question d of 0010).
5. If frozen tasks are skipped (one of the ways in question b of 0010), a series ends when its template
   or the parent of its occurrences is frozen, instead of failing on every hourly run.
6. This record does not change where series templates lie; whether they must move out of the data
   room is open (question g of 0010).

## Alternatives considered

- **A fixed number of tasks per run:** the cost of one escalation depends on its targets and subtasks; a
  fixed count can still exceed what one order may write.
- **One order per task:** a scheduled operation answers once; resumable runs exist only for upgrade
  hooks.
- **Creating the next occurrence in any room of the completed task:** in a tray room it would keep an
  ordinary placement there, and the former assignee would keep access after the assignment ends.
- **Blocking or limiting freezing instead of skipping:** still open (question b of 0010).

## Consequences

A run escalates fewer tasks when targets lack trays or tasks have many subtasks; a backlog is worked
off over the hourly runs. What was skipped or not looked at is visible only in the result of the run,
which operators should watch. Under the skipping way an open frozen task is never escalated. A foreign
lock on one overdue task holds up all escalations of the tenant until it ends.
