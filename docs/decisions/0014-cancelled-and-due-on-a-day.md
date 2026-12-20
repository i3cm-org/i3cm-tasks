# 0014 — A cancelled task is closed like a done one; a task is due at a time or on a day

- Status: accepted
- Date: 2026-12-20

Amends [0003](0003-overdue-is-derived.md) (overdue for tasks due on a day),
[0004](0004-completion-on-every-path.md) (closing by `cancelled`) and
[0009](0009-calendar-through-the-public-api.md) (the calendar's sources).

## Context

Modules that keep steps as tasks need to end a task without a result, and need a due date that is
a day, not a moment. Before, `done` was the only end, and `due` a point in time: a task due "on the
24th" stored at local midnight fell on the 23rd in UTC views, at noon it showed as a clock time and
was overdue at noon.

0.7.0-alpha.3 kept `due` at noon UTC of the day as a mirror, so that everything reading `due` went
on working. That was a second copy of one fact, and writing `due` silently changed the kind of a
task. 0.7.0-alpha.4 drops the mirror.

## Decision

1. `status` gets the value `cancelled`. `done` and `cancelled` both close a task: views of open
   tasks, the named filter `open`, escalation and the calendar leave it out; it gets `doneAt`; the
   series goes on with its next occurrence, because one skipped occurrence does not end a series.
   Removing the rule ends it.
2. A task is due either at a time (`due`) or on a day (`dueDate`), never both. `checkRule` refuses
   a task with both when an order writes `due` or `dueDate` (`tasks.due_and_due_date`); changing the kind means clearing the old attribute
   in the same order.
3. Filters of views and escalation treat both: a task due on a day is overdue from the next day on
   in the tenant's time zone (`dueDate < today()`). The calendar reads `dueDate` as a source of its
   own and shows such a task on its day without a time.
4. Views that group by the due day group by `due` until the kernel can group by either of two
   attributes; tasks due on a day stand under "—" there meanwhile.
5. The successor of a task due on a day is due on a day: the rule counts from noon UTC of the former
   day, and the successor gets the day (UTC) of the date it gives.

## Alternatives considered

- **A marker beside `done` instead of a status:** every module would have to repeat it in every
  filter.
- **`due` at noon UTC as a mirror of `dueDate` (0.7.0-alpha.3):** two copies of one fact; a write of
  `due` turned a task due on a day into one due at a time without notice.
- **Only `due`, with a convention (noon UTC):** the calendar would show a time, and overdue would
  start at noon.

## Consequences

- Modules that filter open tasks by `status != 'done'` must use `@tasks:open`; modules that read
  due dates must read both attributes.
- Until the kernel groups by either of two attributes, tasks due on a day are not grouped by their
  day in the views by due day.
