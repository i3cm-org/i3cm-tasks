# 0016 — Trays are room kinds with seats; absences seat a deputy

- Status: accepted
- Date: 2026-12-28

Supersedes [0012](0012-interim-version-without-placement-rules.md) and refines
[0010](0010-assignee-access-through-trays.md) items 3 and 6.

## Context

The interim version ([0012](0012-interim-version-without-placement-rules.md)) loaded on a kernel
without placement rules and without a way for a module to assign profiles at the rooms it keeps, so
assigning a task gave no access. The kernel now declares placement rules in module packages and is
adding room kinds: a module declares a kind of room, the type and reference that serve it, and named
seats, each giving fixed profiles to whoever sits on it. A seat is a group with memberships, filled
only by the module's own code; the kernel keeps the rights. Trays
([0010](0010-assignee-access-through-trays.md)) can therefore be built without the module assigning
profiles itself.

People are also absent. While someone is away, a deputy should read what lies in that person's tray,
without taking over the work.

## Decision

1. The module declares two room kinds: `tray` (served by `tasks:Tray.taskRoom`, a folder, seats
   `holder` with `tasks:assignee` and `tasks:absenceOwner` and `deputy` with `tasks:deputy`) and
   `watch` (served by `tasks:Tray.watchRoom`, seat `holder` with `tasks:escalation`). All seats are
   filled by the module's operations only.
2. A holder's trays are set up in one order of the module's account: create both rooms under
   `tasks-trays` with their kinds, attach `tasks:Tray`, link `taskRoom` and `watchRoom` (both in the
   same order, so the placement rules always find their target) and seat the holder in both rooms. The
   module neither places tasks nor assigns profiles: the kernel's placement rules `tray` and `watch`
   place a task into the rooms of its assignees and escalation targets.
3. A person account gets its trays when it is created; any other holder (a group, an agent or service
   account) at its first link as an assignee or escalation target. An account an agent acts for on
   behalf of a person (a delegated account) gets no tray, since it may not sit on a seat. Activating
   and upgrading the module set up the trays of all person accounts and of the holders of open tasks,
   in sections.
4. The profiles of the seats name no room and are flat; they act at the room of the seat.
   `tasks:worker` deletes on the room `tasks` only; the module's account deletes and freezes on the
   rooms `tasks` and `tasks-trays`. The module no longer refuses to delete objects of other modules
   with a task: the right to delete at the room decides, as the kernel's rule of transition has it.
5. A new type `tasks:Absence` (`from`, `until`, whole days inclusive, and an optional `deputy`, an
   account's ID) lies in its holder's task tray. While an absence runs, its deputy sits on the seat
   `deputy` of that tray and reads what lies there. The module syncs the seat when an absence is
   written and every hour, by state: whoever should sit sits, whoever should not is unseated. A deputy
   must be another account, not a group and not delegated; an agent acting for a person sets no deputy.
   Absences that ended more than 30 days ago are deleted by the daily repair.

## Alternatives considered

- **The module assigns `tasks:assignee` at each tray room itself:** needs a right to assign profiles
  at rooms the kernel does not give modules; seats keep that with the kernel.
- **Placing tasks from the module's code:** the placement rules do it in the same order as the link,
  and recompute in the background after an upgrade.
- **A deputy as a second assignee:** would give write and change the task's data; a seat gives read
  for the time of the absence only.
- **Absences as a facet on the account:** the module may not write the kernel's account types; an
  object in the holder's own tray is reached by the holder's seat.

## Consequences

- Assigning a task gives access again, also to groups and agent accounts that are not delegated.
- The module needs a kernel with room kinds, seats and folders; an older kernel refuses the install.
- Item 4 needs rights on the room alone (a right without `types`). The first kernel with room kinds
  and seats does not read them yet: every right there names its types, and a module part with a
  right without them is not loaded. Until the kernel reads them, this version does not install.
- Item 2 needs placement rules that step over a reference to a facet of its target type
  (`assignees.taskRoom`: `assignees` points at `base:Carrier`, `taskRoom` belongs to `tasks:Tray`). The
  first kernel with room kinds and seats resolves the second end on the target type alone and refuses
  the rules (`placement.bad_target`); this version needs a kernel that resolves it on the facets too.
- A tray order fails as a whole when the kernel refuses a part of it; the hook then refuses the order,
  link or account that caused it, with the kernel's error in the message.
- The hourly sync is the safety net for absences that begin or end without being written. Seats are
  memberships, which the kernel does not write inside an explicit transaction: the module seats and
  unseats in its open order only.
