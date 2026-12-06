# 0009 — The calendar is browser code that reads through the public API with the caller's token

- Status: accepted
- Date: 2026-11-29

## Context

People want the dates of their tasks as a month or week: due dates, deadlines with their direction,
advance reminders, appointments, resubmissions and follow-ups. A calendar must show exactly what the
user may read, like the views, and must not become a second place where rights are decided.

## Decision

1. A page "Calendar" of the module with a component `<tasks-calendar>`, month (whole weeks) or week,
   Monday to Sunday, in the browser's time zone.
2. It reads through the public API with the caller's token: per date attribute and range a list request
   by range on the indexed attribute, then the tasks in batches of 200. The server returns only what
   the caller may read; the client checks no rights of its own.
3. Done tasks are filtered in the client, because a range request cannot be combined with a filter;
   they can be shown on request.
4. It reads at most 5,000 dates per date attribute and range and says so when there are more, instead
   of loading without limit.
5. Each date kind can be hidden; a deadline is marked by its direction.

## Alternatives considered

- **A server-side calendar operation of the module:** it would run with its own identity and would have
  to repeat the rights of the caller.
- **A calendar view in the generic view language:** views group by values; they cannot lay out weeks or
  combine several date attributes.
- **Loading without a limit:** a large tenant could make the page unusable.

## Consequences

The calendar is consistent with the views by construction and adds no load beyond read requests. It
needs the frame's address scheme to open a task. In a very busy range it shows a notice and points to
the views.
