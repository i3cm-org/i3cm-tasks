# 0014 — A cancelled task is closed like a done one; a task due on a day keeps `due` at noon UTC

- Status: proposed (implemented in 0.7.0-alpha.3)
- Date: 2026-12-20

Amends [0003](0003-overdue-is-derived.md) (overdue for tasks due on a day),
[0004](0004-completion-on-every-path.md) (closing by `cancelled`) and
[0009](0009-calendar-through-the-public-api.md) (the calendar's range).

## Context

Modules that keep steps as tasks need to end a task without a result, and need a due date that is
a day, not a moment. Before, `done` was the only end, and `due` a point in time: a task due "on the
24th" stored at local midnight fell on the 23rd in UTC views, at noon it showed as a clock time and
was overdue at noon. Every view, filter and other module reads `due`.

## Decision

1. `status` gets the value `cancelled`. `done` and `cancelled` both close a task: views of open
   tasks, the named filter `open`, escalation and the calendar leave it out; it gets `doneAt`; the
   series goes on with its next occurrence, because one skipped occurrence does not end a series.
   Removing the rule ends it.
2. A new attribute `dueDate` (a day) marks a task due on a day. The after hook `onDue` keeps `due`
   at noon UTC of that day, so whatever reads `due` finds the task on its day in every zone from
   UTC-11 to UTC+11.
3. A `due` written without `dueDate`, or with it but not at noon UTC, makes the task due at a time
   and clears `dueDate`; a noon UTC written with `dueDate` is taken for the mirror of a former day.
4. Views and escalation count a task due on a day as overdue from the next day on in the tenant's
   time zone (`dueDate < today()`); the calendar places it on its day without a time and reads its
   dates one day beyond the shown range.
5. The successor of a task due on a day is due on a day.

## Alternatives considered

- **A marker beside `done` instead of a status:** every module would have to repeat it in every
  filter.
- **Only `due`, with a convention (noon UTC):** the calendar would show a time, and overdue would
  start at noon.
- **`due` at the end of the day in the tenant's zone:** module code does not know the zone, and
  grouping by the UTC day would move the task to another day in zones west of UTC.

## Consequences

- Modules that filter open tasks by `status != 'done'` must use `@tasks:open`; modules that test
  overdue by `due < now()` see tasks due on a day overdue at noon of their day.
- In zones from UTC+12 on, readers of `due` alone see the next day.
- A form that changes only the time of a task due on a day turns it into a task due at that time.
