# 0008 — Assignees and escalation targets reach their tasks through conditions on the task

- Status: superseded by [0012](0012-interim-version-without-placement-rules.md) (from 0.6.0), then by [0010](0010-assignee-access-through-trays.md)
- Date: 2026-11-27

## Context

Most people should see only the tasks assigned to them, or to one of their groups, and the tasks they
may be escalated to; a few manage all tasks. In i3cm rights come only from profiles, which the module
defines and tenant administrators assign; the data may only decide where a right applies. Assigning a
task must not need the right to grant rights.

## Decision

1. Five profiles: `tasks:reader` (read all tasks and deadlines), `tasks:worker` (also write, create,
   delete, place and remove them), `tasks:assignee` (read and write where `assignees = %me`),
   `tasks:escalation` (read where `escalateTo = %me`) and `tasks:system` (worker plus read on
   accounts and groups, only for the module's account).
2. `%me` is the caller and all of their groups, so a task assigned to a group reaches every member.
3. Assigning is an ordinary write on the task plus read on the account or group linked. Workers need
   read on `base:Carrier` (for example through `base:reader`); the module does not add it to
   `tasks:worker`.
4. Assignees may change the task, its assignees included: handing work on is part of their job. This is
   declared as intended self-service on the profile.

## Alternatives considered

- **Assignees as owners with an explicit grant per task:** every assignment would be a change of rights,
  needing the right to grant rights.
- **Assignees who may not change the assignees:** handing a task on would need a worker every time.
- **Read on carriers inside `tasks:worker`:** a tasks profile would quietly grant visibility of all
  accounts and groups.

## Consequences

A tenant administrator assigns `tasks:assignee` and `tasks:escalation` broadly; the data decides the
rest. Assignees can remove themselves from a task and lose access in the same step. The kernel 0.12 no
longer accepts rights with conditions in module packages; the planned successor is
[0010](0010-assignee-access-through-trays.md).
