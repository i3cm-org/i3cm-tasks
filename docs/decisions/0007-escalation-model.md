# 0007 — Escalation marks a task once and adds its targets to the assignees

- Status: accepted
- Date: 2026-11-27

## Context

Overdue work and deadlines against us must reach someone who can act before it is too late. Deadlines
for us (the other side must act) need no escalation. A notification channel is not part of the module;
the views ("My tasks") are where people look.

## Decision

1. A schedule `escalate` runs hourly as the module's account.
2. It escalates open, not yet escalated tasks that are either a deadline against us whose advance
   reminder date has come (without one: whose due date has passed), or a task without a deadline whose
   due date has passed. Deadlines for us are not escalated.
3. Escalating sets `escalatedAt` and links the targets in `escalateTo` (accounts or groups) as additional
   assignees, so the task shows under their "My tasks". A task without targets is only marked.
4. A task is escalated once; emptying `escalatedAt` arms it again.
5. A run handles at most 200 tasks; the rest follow in the next run.
6. The module's account gets what a worker may on tasks plus read on accounts and groups, and nothing
   more.

## Alternatives considered

- **Escalating deadlines at their due date:** too late for a deadline against us; the advance reminder
  is the point at which someone must still be able to act.
- **Escalating repeatedly every run:** assignee lists would only grow, and nobody could mark an
  escalation as handled.
- **A separate escalation status:** it would compete with the working status ([0003](0003-overdue-is-derived.md)).

## Consequences

Escalation reuses responsibility and the existing views; targets see escalated work where they already
look, and the view "Escalated" lists it. Targets can see the task before escalation through the profile
`tasks:escalation`. The hourly rhythm means an escalation may come up to an hour after the date.
