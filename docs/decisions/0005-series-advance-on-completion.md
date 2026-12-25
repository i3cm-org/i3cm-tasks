# 0005 — A series advances when its current task is done, by a rule only on its template

- Status: accepted
- Date: 2026-11-29

## Context

Recurring work (a monthly report, a yearly inspection) should not pile up: if one occurrence is late,
the next must not appear on top of it. The new occurrence should carry over what the completed one
had: assignees, related objects, the deadline facet and the relative dates. The kernel's generators can
clone templates on a calendar, but they know fewer rule parts than recurring tasks need.

## Decision

1. A series is a task with a rule in `recurrence` (RFC 5545): its template. Occurrences point to it with
   `series`; the template points to the latest one with `current`. The rule stays on the template.
2. The next occurrence is created once the current one is done, not on a calendar. Its `due` is the first
   date of the rule after the day of the completed task's `due`, at the same time of day.
3. It keeps subject and description, shifts `plannedAt`, `deferredTo` and `reminderAt` by the same
   distance, carries the deadline facet over, and is linked to the same assignees, related objects,
   parent and escalation targets, as far as its creator can see them.
4. It is created exactly once: the completed task gets `advancedAt`, and the write expects the versions
   of template and task.
5. The module implements the rule parts it needs itself (daily to yearly, `INTERVAL`, `BYDAY` with
   ordinals, `BYMONTHDAY` with negative days, `UNTIL`, `COUNT`), in UTC; a rule with any other part is
   refused when it is written.

## Alternatives considered

- **Cloning templates with the kernel's generators:** they clone by the calendar, so a late task would
  be doubled; they lack yearly rules, ordinals, negative month days, `UNTIL` and `COUNT`; and they copy a
  fixed template instead of the completed task.
- **The rule on every occurrence:** changing or ending a series would mean finding the right copy;
  occurrences would look like templates.
- **A general recurrence library:** larger, with a time-zone database inside the WebAssembly component,
  for rule parts nobody asked for.

## Consequences

*(Refined in [0015](0015-closed-trees-freeze-and-templates-dissolve.md): the template of a running
series and its current occurrence are not frozen with the closed stock until the series ended, and
deleting the template unlinks `series` at its occurrences, which stay as single tasks.)*

Late work does not multiply. Only rules the module can run are accepted, and a refused rule names the
part. Times are UTC, so a series keeps its UTC time of day across daylight saving changes.
