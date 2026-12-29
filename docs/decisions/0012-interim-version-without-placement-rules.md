# 0012 — An interim version loads on the kernel 0.12 before placement rules exist

- Status: superseded by [0016](0016-trays-as-room-kinds-with-seats.md)
- Date: 2026-12-07

## Context

The kernel 0.12 refuses a module whose profiles carry conditions, minus rights or `_room` paths
(`module.conditions_unsupported`). The profiles `tasks:assignee` and `tasks:escalation`
([0008](0008-access-from-data-conditions.md)) depend on conditions, so version 0.5 does not load
there. Their successor ([0010](0010-assignee-access-through-trays.md)) needs two parts the kernel does
not ship yet: placement rules declared by a module, and a way for the module's account to assign a
profile at a room. Without them the module cannot give assignees access through rooms. A version that
loads on the kernel 0.12 is needed before then, to run the module and show it on that kernel.

## Decision

1. Two versions. 0.6.0 is an interim version that loads on the kernel 0.12 without placement rules;
   the next version brings the design of [0010](0010-assignee-access-through-trays.md).
2. No profile carries a condition, a minus right or `selfService`. `tasks:reader` and `tasks:worker`
   keep their rights in the root room.
3. `tasks:assignee` and `tasks:escalation` name the new module room `tasks-trays`, where 0.6.0 places
   nothing. Naming the root room instead would open all tasks to everyone who holds them, and the
   kernel requires a room on every right. Once the kernel allows profiles without a fixed room, these
   two profiles name none.
4. `tasks:worker` loses `place` and `remove` already in 0.6.0.
5. The hook handler `onDone` is marked `hookOnly`. No operation is marked `impersonates` and none is
   a data source. No operation moves a task under another parent; a subtask is hung under its parent
   when it is created.
6. The next occurrence of a series is placed using only what the acting identity sees: a room of the
   completed occurrence it reads and may create in; otherwise the module room `tasks`, when the
   identity may create a task beside the completed occurrence; otherwise it stays pending. The
   module reads no rooms on its own account: a room the identity may not read must not be revealed
   to it, not even by id. Before hanging the successor under a parent task, the module asks for write
   on the parent's task part; without it the successor stays pending, and the parent is never
   dropped for that reason. Accepted gaps until the kernel can create an object in the same rooms and
   under the same parent as another ([0013](0013-next-occurrence-in-the-same-rooms.md)): successors of
   identities that read no rooms move to `tasks` for good; completing can fail for identities that
   may create only in single rooms they do not read; one room instead of all; and no parent where the
   identity cannot read it. This item replaces, for 0.6.0, the room choice in
   [0010](0010-assignee-access-through-trays.md) (d) and
   [0011](0011-escalation-and-series-under-rooms.md) item 4.
7. 0.6.0 is stated as narrowing access, with two named exceptions, and as meant for test instances,
   not for tenants in which people work on their tasks with `tasks:assignee` alone.

## Alternatives considered

- **Wait for the kernel's placement rules:** the module would not load on the kernel 0.12 at all until
  then.
- **`tasks:assignee` and `tasks:escalation` in the root room without conditions:** every existing
  assignment of them would become full access to all tasks.
- **Choosing the room of the next occurrence on the module's account** (a data source that reads the
  rooms of the occurrence for the identity): it would reveal rooms the identity may not read.
- **Dropping the two profiles in 0.6.0:** the next version needs them again under the same names, and
  existing assignments would be lost.

## Consequences

Until the next version, assigning a task or naming an escalation target gives nobody access. Accounts
that hold only `tasks:assignee` or only `tasks:escalation` lose access to their tasks; accounts with
`tasks:reader` and `tasks:assignee` keep reading all tasks but no longer write theirs. Rights grow in
two cases: an assignment of `tasks:assignee` or `tasks:escalation` made at a room under 0.5 now gives
every task in that room and below it, which the module can neither see nor undo, so tenant
administrators must end such assignments before installing; and on the kernel 0.12 rights on a task
reach its subtasks, also in rooms where the person has no rights. Not enforced: a worker may create a
task directly in `tasks-trays`, where everyone holding `tasks:assignee` without a room reaches it.
Tenant administrators can give access by hand: a room, the tasks placed in it, and `tasks:assignee`
assigned at that room. The details are in the
[tenant administration guide](../tenant-admin/README.md#interim-version-060).
