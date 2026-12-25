# 0011 — Escalation and series under rooms: a cost budget, skipping and a room choice (planned)

- Status: accepted (planned; implementation in progress)
- Date: 2026-12-06

Planned for the version of the module for the kernel 0.12; not part of the current releases. It
depends on [0010](0010-assignee-access-through-trays.md); the letters below refer to its
[decided questions](0010-assignee-access-through-trays.md#decided-questions).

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
   stopped looking at candidates. Skipped tasks do not count against the budget. The candidate filter
   already leaves frozen tasks out, so the reason `frozen` only covers tasks frozen between the query
   and the order (b of 0010).
3. An escalation that no longer fits the budget is not written at all, not even part of its links: no
   half-written order. An unforeseeable refusal (a lock, a task frozen in between) ends the run with the
   error; nothing is escalated and the next run tries again.
4. *Superseded: for 0.6.0 by [0012](0012-interim-version-without-placement-rules.md) item 6, as
   planned by [0013](0013-next-occurrence-in-the-same-rooms.md).* The next occurrence of a series is
   created in a room chosen from the rooms of the completed task
   in which the acting identity may create tasks: tray rooms are excluded; otherwise the first
   remaining room; otherwise the module room `tasks`, if the acting identity may create there;
   otherwise there is no room, and `complete`, `onDone` and `adoptSeries` leave the next occurrence
   pending while `advance` answers with an error. The module makes this choice from the origin of
   each placement, which the kernel shows per room (d of 0010).
5. A series ends, and reports this, when its template or the parent of its occurrences is frozen,
   instead of failing on every hourly run. No new occurrence is added to a frozen whole (b of 0010).
6. Series templates stay where they are: the template is the first real task of the series, in the
   ordinary data, not in a parking room (g of 0010).

## Alternatives considered

- **A fixed number of tasks per run:** the cost of one escalation depends on its targets and subtasks; a
  fixed count can still exceed what one order may write.
- **One order per task:** a scheduled operation answers once; resumable runs exist only for upgrade
  hooks.
- **Creating the next occurrence in any room of the completed task:** in a tray room it would keep an
  ordinary placement there, and the former assignee would keep access after the assignment ends.
  *(The reasoning stands; how the rooms are chosen is superseded by
  [0013](0013-next-occurrence-in-the-same-rooms.md).)*
- **Blocking or limiting freezing instead of skipping:** not chosen; forbidding freezing or limiting it
  by a hook to completed tasks would constrain other modules without a concrete need. A hook on freezing
  may follow once tasks are actually frozen in practice. *(Since 0.8.0-alpha.1 the marker
  `tasks:Open`, `@noFreeze`, keeps open tasks from being frozen; since 0.8.0-alpha.3 the module
  freezes trees closed for 30 days itself:
  [0015](0015-closed-trees-freeze-and-templates-dissolve.md).)*
- **A separate series template in a parking room:** not needed; the template is the first real task.

## Consequences

A run escalates fewer tasks when targets lack trays or tasks have many subtasks; a backlog is worked
off over the hourly runs. What was skipped or not looked at is visible only in the result of the run,
which operators should watch. An open frozen task is never escalated, and a series whose template or
parent is frozen ends. A foreign
lock on one overdue task holds up all escalations of the tenant until it ends.
