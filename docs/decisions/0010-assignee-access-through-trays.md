# 0010 — Assignee access through rooms per account or group instead of conditions (planned)

- Status: accepted; items 3 and 6 refined by [0016](0016-trays-as-room-kinds-with-seats.md)
- Date: 2026-12-06

Built in 0.9.0-alpha.1 on the kernel's room kinds and seats
([0016](0016-trays-as-room-kinds-with-seats.md)): the module no longer assigns `tasks:assignee` and
`tasks:escalation` itself (item 3) but seats the holder in its rooms, and the migration also sets up
the trays of every person account (item 6). The design is decided; the questions that were open in the first proposal and how they were decided are
listed under [Decided questions](#decided-questions).

## Context

The kernel 0.12 no longer accepts rights with conditions in module packages and replaces them with
rooms and placement rules: an object may lie in several rooms, and a rule declared by a module places
it in rooms derived from its data. The profiles `tasks:assignee` and `tasks:escalation`
([0008](0008-access-from-data-conditions.md)) depend on conditions and must be rebuilt.

## Decision

1. A new facet `tasks:Tray` on accounts and groups names two rooms the module keeps for that holder:
   one for tasks assigned to it, one for tasks it may be escalated to. The facet carries one
   attribute, `traySince`, used to find holders. The rooms lie in a module room of their own,
   `tasks-trays`, below the root room, not below the room `tasks`, so that rights given at `tasks` do
   not reach them.
2. Two placement rules put a task into the task room of each assignee and the watch room of each
   escalation target. Removing an assignee removes exactly that placement.
3. The module's account creates a holder's tray at its first assignment and assigns `tasks:assignee` and
   `tasks:escalation` at those two rooms; the profiles lose their conditions. Only the module's account
   writes trays and places objects in rooms, so changes to rooms stay rare. A hook on linking
   `assignees` and `escalateTo` sets the tray up.
4. Anyone who may write a task may give any rights holder (people, groups, agent and service accounts)
   read and write on the task and its subtasks by assigning it ([a](#decided-questions)).
5. Workers lose the rights to place and remove tasks. There is no operation to move tasks between
   rooms, and a task is hung under its parent only when it is created; re-hanging it later is not
   offered for now ([c](#decided-questions)).
6. On a module upgrade the module's migration only attaches the trays of existing holders. The kernel
   then recomputes the placements itself, in the background and in batches, after the upgrade hooks.
   In normal operation an order that would move too many placements is reported as oversized. A daily
   repair schedule removes rooms of holders that no longer exist and empty tray rooms.
7. Escalation and series are adapted to objects in several rooms and to frozen objects; see
   [0011](0011-escalation-and-series-under-rooms.md).

## Alternatives considered

- **Keeping conditions:** not possible; such a package is refused by the kernel 0.12.
- **Trays as objects of their own pointing to the holder:** a placement rule needs the room reference on
  the object it reaches through `assignees`, which is the holder itself.
- **Trays below the room `tasks` or in a parking room:** rights and blocks at `tasks` would reach all
  assigned tasks; placing across a parking boundary is not allowed.
- **Restricting who may grant access by assigning:** not done without a concrete use case that needs it.
- **An operation to move tasks between rooms:** rights rooms are not the filing structure; see (c).
- **An operation to re-hang a task under another parent later:** not offered without a concrete use
  case; see (c).

## Decided questions

- **(a) Who may grant access by assigning.** Anyone who may write a task may give any rights holder —
  people, groups, and also agent and service accounts — read and write on it and its subtasks by
  assigning it. They only pass on rights they hold themselves. Only the module's own account places
  objects in rooms, so room changes stay rare. A restriction will be added only for a concrete use case.
- **(b) Frozen tasks.** Escalation and series skip frozen tasks and report them. *(Refined in
  [0011](0011-escalation-and-series-under-rooms.md) item 2: escalation leaves frozen tasks out of its
  candidates without naming them, so they are not reported every hour; only a task frozen during a
  run is named.)* If the parent of a
  series' occurrences, or the template itself, is frozen, the series ends and this is reported. No new
  parts are added to a frozen whole. A hook on freezing may follow once tasks are actually frozen in
  practice. *(Since 0.8.0-alpha.3 the module itself freezes trees closed for 30 days, and leaves
  running series alone: [0015](0015-closed-trees-freeze-and-templates-dissolve.md).)*
- **(c) Moving tasks.** This version has no operation to move tasks between rooms. Rights rooms are not
  the filing structure; moving between filing places is done by the modules that own them. A subtask is
  hung under its parent when it is created: a plain reference set in the create order, which needs
  write on the parent task. Moving a task under a different parent later is not offered; it comes only
  with a concrete use case. Since hanging a task under a parent passes all rights on the parent
  (including delete, freeze, derive and history) to it, that later move would need its own checks.
- **(d) Room of the next occurrence.** *Superseded: for 0.6.0 by
  [0012](0012-interim-version-without-placement-rules.md) item 6, as planned by
  [0013](0013-next-occurrence-in-the-same-rooms.md). The module no longer chooses a room from the
  origin of placements.* The kernel shows, for each room of an object, where the
  placement comes from: an ordinary placement, a placement rule, or the whole the object is part of.
  The module chooses from this: tray rooms are excluded; then the first remaining room of the completed
  task; otherwise the module room `tasks`, if the acting identity may create there; otherwise there is
  no room, and `complete`, `onDone` and `adoptSeries` leave the next occurrence pending while
  `advance` answers with an error.
- **(e) Deleting an account or group that holds trays.** Deleting it ends its tray links without
  extra rights in those rooms; nothing blocks the deletion for that reason. Tray rooms left empty are
  cleaned up by the daily repair. *(Refined in
  [0015](0015-closed-trees-freeze-and-templates-dissolve.md): open tasks that name the account or
  group in `assignees` or `escalateTo` hold it back where the kernel counts references; closed tasks
  only until they are frozen. The record of an escalation names its targets as text and holds nobody
  back. From 0.8.0-alpha.7 `assignees` and `escalateTo` are weak references: no task holds an account
  or group back; its delete ends the links.)*
- **(f) Rights passed to subtasks.** All kinds of rights on a whole — read, write, delete, freeze,
  derive and history — pass to its parts. The planned limit is four levels; the kernel confirms it when
  it ships object protection.
- **(g) Series templates.** The template stays the first real task of the series, in the ordinary data,
  not in a separate parking room.

## Open questions

No design questions remain. The kernel still measures how fast the migration places an existing
stock, confirms the four-level limit with object protection, and writes down that deleting a
holder ends its tray links.

## Consequences

Access no longer depends only on profiles assigned by an administrator: anyone who may write a task
can grant access by assigning, limited to the rights they hold. Placements are data the kernel can
index and audit. Tenant administrators no longer assign the two profiles themselves. The module's
account gains rights on rooms and assignments in its own module room. Escalation and series change: a
cost budget per run with skipped and truncated results, a room choice for the next occurrence, and
skipping of frozen tasks ([0011](0011-escalation-and-series-under-rooms.md)). After an upgrade, the
new access applies to existing tasks once the kernel has finished recomputing their placements in the
background. Deleting an account or group with trays is not blocked by them.
