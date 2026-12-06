# 0010 — Assignee access through rooms per account or group instead of conditions (planned)

- Status: proposed
- Date: 2026-12-06

Planned (in progress) for the kernel 0.12 line; not part of the current releases.

## Context

The kernel 0.12 no longer accepts rights with conditions in module packages and replaces them with
rooms and placement rules: an object may lie in several rooms, and a rule declared by a module places
it in rooms derived from its data. The profiles `tasks:assignee` and `tasks:escalation`
([0008](0008-access-from-data-conditions.md)) depend on conditions and must be rebuilt without changing
what people see.

## Decision

1. A new facet `tasks:Tray` on accounts and groups names two rooms the module keeps for that holder: one
   for tasks assigned to it, one for tasks it may be escalated to. The rooms lie in a module room of
   their own below the root room, not below the room `tasks`, so that rights given at `tasks` do not
   reach them.
2. Two placement rules put a task into the task room of each assignee and the watch room of each
   escalation target. Removing an assignee removes exactly that placement.
3. The module's account creates a holder's tray at its first assignment and assigns `tasks:assignee` and
   `tasks:escalation` at those two rooms; the profiles lose their conditions. Only the module's account
   writes trays.
4. Workers lose the rights to place and remove tasks; an operation `setParent` moves a task below
   another one with the checks this needs.
5. A lifecycle hook migrates existing assigned tasks in bounded steps; a daily repair schedule removes
   rooms of holders that no longer exist.
6. Escalation and series stay as they are, adapted to frozen objects and to objects in several rooms.

## Alternatives considered

- **Keeping conditions:** not possible; such a package is refused by the kernel 0.12.
- **Trays as objects of their own pointing to the holder:** a placement rule needs the room reference on
  the object it reaches through `assignees`, which is the holder itself.
- **Trays below the room `tasks` or in a parking room:** rights and blocks at `tasks` would reach all
  assigned tasks; placing across a parking boundary is not allowed.

## Consequences

Access follows the same data as before (who is assigned, who is a target), but through placements the
kernel can index and audit. Tenant administrators no longer assign the two profiles themselves. The
module's account gains rights on rooms and assignments in its own module room. Upgrading needs the
migration to finish before the new access applies to existing tasks.
