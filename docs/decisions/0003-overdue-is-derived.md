# 0003 — Dates are separate attributes, and "overdue" is derived, not a status

- Status: accepted
- Date: 2026-11-26

## Context

A task has several dates with different meanings: when it is due, until when it is put aside, when to
follow up on someone else, when it is planned to be done. A status "overdue" would have to be set by a
job at the right moment and would fight with the working status.

## Decision

1. The status has four values: `open`, `in_progress`, `waiting`, `done`.
2. The dates are separate, indexed attributes: `due`, `deferredTo` (resubmission), `followUpAt`
   (follow-up while waiting) and `plannedAt` (appointment). `doneAt` records completion.
3. "Overdue" is derived from `due` and the current time in the views (`due < now()`), never stored.

## Alternatives considered

- **An overdue status set by a schedule:** it would be wrong between runs and would overwrite the
  working status.
- **One generic date with a kind:** views and the calendar could not filter and group by meaning.

## Consequences

Every view is a plain filter, evaluated when it is read, and always current. The calendar shows each
date kind on its own. Escalation marks tasks with a time stamp of its own (`escalatedAt`) rather than a
status ([0007](0007-escalation-model.md)).
