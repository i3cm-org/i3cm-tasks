// Checks of the module declaration (i3cm/module.ts) read as text, without the kernel: the kernel
// refuses a package whose profiles carry conditions or minus rights, and the hook handlers must not
// be callable from outside. Run with: node --test test/module.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const moduleTs = readFileSync(root + "i3cm/module.ts", "utf8");

/** The text without block and line comments. */
function stripComments(text) {
  return text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"])\/\/.*$/gm, "$1");
}

/** The block `export const <name> … ];`, found and cut after comments are removed, so a
 *  commented-out declaration is never taken for the real one. */
function block(text, name) {
  const code = stripComments(text);
  const m = new RegExp(`^export\\s+const\\s+${name}\\b`, "m").exec(code);
  assert.ok(m, `module.ts declares ${name}`);
  const end = code.indexOf("\n];", m.index);
  assert.notEqual(end, -1, `the block ${name} ends with "];"`);
  return code.slice(m.index, end + 3);
}

/** The entries `{ name: "…", … }` of a block, by name. */
function entries(text, name) {
  const out = new Map();
  for (const m of block(text, name).matchAll(/\{\s*name:\s*"([^"]+)"([^{}]*?)\}/g)) out.set(m[1], m[2]);
  return out;
}

/** What the kernel would refuse, or what must not be in the profiles: a list of findings. */
function profileFindings(text) {
  const profiles = block(text, "profiles");
  const found = [];
  // keys may be written plain or quoted
  if (/["']?\bwhen["']?\s*:/.test(profiles)) found.push("when");
  if (/["']?\bsign["']?\s*:\s*["']-["']/.test(profiles)) found.push('sign: "-"');
  if (/_room/.test(profiles)) found.push("_room");
  if (/\bselfService\b/.test(profiles)) found.push("selfService");
  return found;
}

test("profiles carry no conditions, no minus rights, no _room paths and no selfService", () => {
  assert.deepEqual(profileFindings(moduleTs), []);
});

test("a condition put back into a profile is found", () => {
  const withWhen = moduleTs.replace(
    /room: "tasks-trays" \}/,
    'room: "root", when: "assignees = %me" }',
  );
  assert.notEqual(withWhen, moduleTs);
  assert.deepEqual(profileFindings(withWhen), ["when"]);
  const withMinus = moduleTs.replace('sign: "+"', 'sign: "-"');
  assert.deepEqual(profileFindings(withMinus), ['sign: "-"']);
  const withSelfService = moduleTs.replace('{ name: "worker",', '{ name: "worker", selfService: "x",');
  assert.deepEqual(profileFindings(withSelfService), ["selfService"]);
  const quotedWhen = moduleTs.replace(/room: "tasks-trays" \}/, `room: "root", "when": "assignees = %me" }`);
  assert.deepEqual(profileFindings(quotedWhen), ["when"]);
  const singleMinus = moduleTs.replace('sign: "+"', "'sign': '-'");
  assert.deepEqual(profileFindings(singleMinus), ['sign: "-"']);
});

test("a commented-out block is not taken for the declaration", () => {
  const decoy = moduleTs.replace(
    "export const profiles",
    "// export const profiles: ProfileDef[] = [\n//  { name: \"x\" },\n// ];\nexport const profiles",
  );
  assert.notEqual(decoy, moduleTs);
  assert.equal(block(decoy, "profiles"), block(moduleTs, "profiles"));
  const withWhen = decoy.replace(/room: "tasks-trays" \}/, 'room: "root", when: "assignees = %me" }');
  assert.deepEqual(profileFindings(withWhen), ["when"]);
});

test("a commented-out condition does not count", () => {
  const commented = moduleTs.replace(
    '{ name: "reader", rights: [',
    '{ name: "reader", /* when: "assignees = %me" */ rights: [',
  );
  assert.notEqual(commented, moduleTs);
  assert.deepEqual(profileFindings(commented), []);
});

/** The profiles that name no room: those of the seats, which act at the room of the seat, and
 *  those an administrator assigns at a room of the trays. */
const ROOMLESS = ["assignee", "absenceOwner", "escalation", "deputy", "absenceOffice", "absenceReader"];

/** The rights of one profile, as written. */
function profileRights(name) {
  const p = block(moduleTs, "profiles").match(new RegExp(`name:\\s*"${name}"[\\s\\S]*?\\] \\},`));
  assert.ok(p, `the profile ${name} is declared`);
  return [...p[0].matchAll(/\{\s*sign:[^{}]*\}/g)].map((m) => m[0]);
}

test("every right of the other profiles names a room; the profiles of the seats name none", () => {
  for (const name of ["reader", "worker", "system"]) {
    for (const r of profileRights(name)) assert.match(r, /room:\s*"[^"]+"/, `${name}: ${r}`);
  }
  for (const name of ROOMLESS) {
    const rights = profileRights(name);
    assert.ok(rights.length > 0, name);
    for (const r of rights) assert.doesNotMatch(r, /\broom:/, `${name}: ${r}`);
  }
});

test("workers neither place nor remove", () => {
  const worker = block(moduleTs, "profiles").match(/name:\s*"worker"[\s\S]*?\] \},/);
  assert.ok(worker, "the profile worker is declared");
  assert.doesNotMatch(worker[0], /"place"|"remove"/);
});

test("the profiles of the seats are flat, name only the module's types and reserve nothing", () => {
  for (const name of ["assignee", "absenceOwner", "escalation", "deputy"]) {
    const p = block(moduleTs, "profiles").match(new RegExp(`name:\\s*"${name}"[^\\n]*`))[0];
    assert.doesNotMatch(p, /\bincludes\b/, name);
    for (const r of profileRights(name)) {
      // the holder deletes its own absences (and nothing else); no other seat deletes
      const forbidden = name === "absenceOwner" && /types:\s*\["tasks:Absence"\]/.test(r)
        ? /"(grant|place|remove|freeze)"|"\*"/
        : /"(grant|place|remove|delete|freeze)"|"\*"/;
      assert.doesNotMatch(r, forbidden, `${name}: ${r}`);
      for (const t of r.match(/types:\s*\[([^\]]*)\]/)[1].matchAll(/"([^"]+)"/g)) {
        assert.ok(t[1].startsWith("tasks:"), `${name}: ${t[1]}`);
      }
    }
  }
  // the deputy and the watch only read
  for (const name of ["escalation", "deputy", "absenceReader"]) {
    for (const r of profileRights(name)) assert.match(r, /art:\s*\["read"\]/, `${name}: ${r}`);
  }
});

test("the trays are room kinds with seats filled only by the module, and two placement rules fill them", () => {
  const code = stripComments(moduleTs);
  const kinds = code.match(/export const roomKinds[\s\S]*?\n\];/)[0];
  assert.match(kinds, /name:\s*"tray",[\s\S]*?serves:\s*\{\s*type:\s*"tasks:Tray",\s*via:\s*"taskRoom"\s*\},\s*folder:\s*true/);
  assert.match(kinds, /name:\s*"holder",[^\n]*profiles:\s*\["assignee", "absenceOwner"\],\s*fill:\s*"operation"/);
  assert.match(kinds, /name:\s*"deputy",[^\n]*profiles:\s*\["deputy"\],\s*fill:\s*"operation"/);
  assert.match(kinds, /name:\s*"watch",[\s\S]*?serves:\s*\{\s*type:\s*"tasks:Tray",\s*via:\s*"watchRoom"\s*\},\s*seats/);
  assert.match(kinds, /profiles:\s*\["escalation"\],\s*fill:\s*"operation"/);
  assert.doesNotMatch(kinds, /fill:\s*"grant"|single:/);
  const placements = code.match(/export const placements[\s\S]*?\n\];/)[0];
  assert.match(placements, /\{\s*name:\s*"tray",\s*type:\s*"tasks:Task",\s*on:\s*"assignees",\s*action:\s*"place",\s*target:\s*"assignees\.taskRoom",\s*fallback:\s*"@tasks"\s*\}/);
  assert.match(placements, /\{\s*name:\s*"watch",\s*type:\s*"tasks:Task",\s*on:\s*"escalateTo",\s*action:\s*"place",\s*target:\s*"escalateTo\.watchRoom",\s*fallback:\s*"@tasks"\s*\}/);
  // the kinds and the code name the same seats
  const lib = readFileSync(root + "ops/logic/src/lib.rs", "utf8");
  assert.match(lib, /pub const TRAY_KIND: &str = "tasks:tray";/);
  assert.match(lib, /pub const WATCH_KIND: &str = "tasks:watch";/);
  assert.match(lib, /pub const SEAT_HOLDER: &str = "holder";/);
  assert.match(lib, /pub const SEAT_DEPUTY: &str = "deputy";/);
});

test("every operation a hook runs is for hooks only, only the named ones impersonate, none is a data source, setParent, trayRooms and hasParent are not declared", () => {
  const ops = entries(moduleTs, "operations");
  // whatever a hook or a lifecycle hook names, and nothing a schedule names
  const hooked = new Set([...stripComments(moduleTs).matchAll(/\bop:\s*"([^"]+)"/g)].map((m) => m[1]));
  const schedules = /^export\s+const\s+schedules\b.*$/m.exec(stripComments(moduleTs));
  assert.ok(schedules, "module.ts declares schedules");
  const scheduled = new Set([...schedules[0].matchAll(/\bop:\s*"([^"]+)"/g)].map((m) => m[1]));
  assert.ok(scheduled.has("escalate"), "the schedule runs escalate");
  assert.ok(scheduled.has("freezeClosed"), "the schedule runs freezeClosed");
  for (const name of scheduled) hooked.delete(name);
  for (const name of ["onTaskStep", "checkTasks", "onSeriesStart", "onSeriesEnd", "unlinkRoleSeries", "markOpenTasks", "migrateEscalations", "onTaskDelete", "ensureTray", "trayForAccount", "setUpTrays", "onAbsence"]) {
    assert.ok(hooked.has(name), `${name} is run by a hook`);
  }
  for (const name of hooked) {
    assert.ok(ops.has(name), `${name} is declared`);
    assert.match(ops.get(name), /hookOnly:\s*true/, name);
  }
  for (const [name, def] of ops) {
    if (/hookOnly:\s*true/.test(def)) assert.ok(hooked.has(name), `${name} is run by a hook`);
  }
  // onTaskStep settles a task's state as the module's carrier; escalate only tells whether it
  // runs as the module's account; checkTasks only reads
  assert.match(ops.get("onTaskStep"), /impersonates:\s*\["system"\]/);
  // the hooks of the trays and the absences act as the module's account
  for (const name of ["ensureTray", "trayForAccount", "onAbsence"]) {
    assert.match(ops.get(name), /impersonates:\s*\["system"\]/, name);
  }
  // escalate, freezeClosed, syncDeputies and repairTrays only tell whether they run as the
  // module's account
  for (const name of ["escalate", "freezeClosed", "syncDeputies", "repairTrays"]) {
    assert.match(ops.get(name), /impersonates:\s*\["system"\]/, name);
    assert.doesNotMatch(ops.get(name), /\bhookOnly\b/, name);
  }
  for (const [name, def] of ops) {
    if (!["onTaskStep", "onTaskDelete", "escalate", "freezeClosed", "ensureTray", "trayForAccount", "onAbsence", "syncDeputies", "repairTrays"].includes(name)) assert.doesNotMatch(def, /\bimpersonates\b/, name);
  }
  for (const name of ["onDone", "checkRule"]) assert.equal(ops.has(name), false, `${name} is gone`);
  assert.doesNotMatch(block(moduleTs, "operations"), /\bdataSource\b/);
  for (const name of ["setParent", "trayRooms", "hasParent"]) {
    assert.equal(ops.has(name), false, `${name} is not declared`);
    assert.doesNotMatch(block(moduleTs, "operations"), new RegExp(name));
  }
});

test("the module's account keeps the trays only at tasks-trays", () => {
  const system = profileRights("system");
  // onTaskStep tells a module's carrier by base:Registered, read as the carrier of tasks
  assert.ok(system.some((r) => /"base:Registered"/.test(r)));
  // rooms, placing, seating and absences only at tasks-trays
  for (const r of system) {
    if (/"base:Room"|"base:GroupMembership"|"place"|"grant"/.test(r) || (/"tasks:Absence"/.test(r) && /"create"|"write"/.test(r))) assert.match(r, /room:\s*"tasks-trays"/, r);
  }
  for (const [art, type] of [["create", "base:Room"], ["create", "base:Folder"], ["place", "*"], ["grant", "base:GroupMembership"], ["create", "tasks:Absence"]]) {
    assert.ok(system.some((r) => r.includes(`"${art}"`) && r.includes(`"${type}"`)), `${art} ${type}`);
  }
  assert.ok(system.some((r) => /"create"/.test(r) && /"tasks:Tray"/.test(r) && /room:\s*"root"/.test(r)));
});

test("rooms, colour and version", () => {
  const code = stripComments(moduleTs);
  assert.match(code, /export const rooms: string\[\] = \["tasks", "tasks-trays"\];/);
  assert.match(code, /export const color = \{ start: 1 \};/);
  const version = code.match(/export const module = \{[^}]*version:\s*"([^"]+)"/);
  assert.ok(version, "module.version is set");
  const cargo = readFileSync(root + "ops/Cargo.toml", "utf8").match(/^version = "([^"]+)"/m);
  assert.ok(cargo, "ops/Cargo.toml has a workspace version");
  assert.equal(version[1], cargo[1], "module.ts and ops/Cargo.toml name the same version");
});

test("one hook runs after every step of a task, before an update, a detach and a link under a parent, at the end of the order, none at commit", () => {
  const hooks = block(moduleTs, "hooks");
  for (const on of ["create", "update", "attach", "detach"]) {
    assert.match(
      hooks,
      new RegExp(`\\{\\s*type:\\s*"tasks:Task",\\s*on:\\s*"${on}",\\s*phase:\\s*"after",\\s*op:\\s*"onTaskStep"\\s*\\}`),
      on,
    );
  }
  for (const end of ["parent", "subtasks"]) {
    for (const phase of ["after", "before"]) {
      assert.match(
        hooks,
        new RegExp(`on:\\s*"link",\\s*end:\\s*"${end}",\\s*phase:\\s*"${phase}",\\s*op:\\s*"onTaskStep"`),
        `${end} ${phase}`,
      );
    }
  }
  assert.match(
    hooks,
    /\{\s*type:\s*"tasks:Task",\s*phase:\s*"transaction",\s*on:\s*\[[^\]]*"part"[^\]]*\],\s*op:\s*"checkTasks"\s*\}/,
  );
  assert.doesNotMatch(hooks, /phase:\s*"commit"/);
  // the only `before` hooks: the checks on the state before an update, a detach, a link under a
  // parent and a delete
  const before = [...hooks.matchAll(/\{[^{}]*phase:\s*"before"[^{}]*\}/g)].map((m) => m[0]);
  assert.equal(before.length, 5);
  assert.match(before[4], /type:\s*"tasks:Task",\s*on:\s*"delete",\s*phase:\s*"before",\s*op:\s*"onTaskDelete"/);
  for (const [i, on] of ["update", "detach"].entries()) {
    assert.match(before[i], new RegExp(`type:\\s*"tasks:Task",\\s*on:\\s*"${on}",\\s*phase:\\s*"before",\\s*op:\\s*"onTaskStep"`));
  }
  for (const [i, end] of ["parent", "subtasks"].entries()) {
    assert.match(before[i + 2], new RegExp(`type:\\s*"tasks:Task",\\s*on:\\s*"link",\\s*end:\\s*"${end}",\\s*phase:\\s*"before",\\s*op:\\s*"onTaskStep"`));
  }
});

test("the marker tasks:Open is a facet that holds its object open and moves with it", () => {
  const types = readFileSync(root + "i3cm/types/tasks.ts", "utf8");
  assert.match(stripComments(types), /@ns\("tasks"\)\s*@requires\(Task\)\s*@noFreeze\s*@movesWithHost\s*@noClone\s*export class Open \{\}/);
  // only the module's account attaches it; whoever may delete tasks deletes it with its object
  const profiles = block(moduleTs, "profiles");
  const system = profiles.match(/name:\s*"system"[\s\S]*?\] \},/);
  assert.match(system[0], /"tasks:Open"/);
  const worker = profiles.match(/name:\s*"worker"[\s\S]*?\] \},/);
  const open = [...worker[0].matchAll(/\{[^{}]*"tasks:Open"[^{}]*\}/g)].map((m) => m[0]).join(" ");
  assert.doesNotMatch(open, /"create"/);
  assert.match(open, /"delete"/);
  // the upgrade marks the open tasks of earlier versions
  const hooks = block(moduleTs, "hooks");
  for (const on of ["activate", "upgrade"]) {
    assert.match(hooks, new RegExp(`\\{\\s*on:\\s*"${on}",\\s*op:\\s*"markOpenTasks"\\s*\\}`), on);
  }
});

test("the upgrade converts escalatedAt of earlier versions last, after the other lifecycle hooks", () => {
  const hooks = block(moduleTs, "hooks");
  for (const on of ["activate", "upgrade"]) {
    const order = [...hooks.matchAll(new RegExp(`\\{\\s*on:\\s*"${on}",\\s*op:\\s*"([^"]+)"\\s*\\}`, "g"))].map((m) => m[1]);
    assert.deepEqual(order, ["unlinkRoleSeries", "markOpenTasks", "setUpTrays", "migrateEscalations"], on);
  }
});

test("the module needs kernel 0.13.0-beta.7 or later with room kinds, seats, folders and protectedBy", () => {
  assert.match(stripComments(moduleTs), /minKernel:\s*"0\.13\.0-beta\.7"/);
  assert.match(stripComments(moduleTs), /kernelFeatures:\s*\["clone",\s*"blockers",\s*"weak-references",\s*"room-kinds",\s*"seats",\s*"folders",\s*"object-protected-by"\]/);
});

test("a task's links to people and objects are weak; its own structure is not", () => {
  const types = stripComments(readFileSync(root + "i3cm/types/tasks.ts", "utf8"));
  assert.match(types, /import \{[^}]*\bweak\b[^}]*\} from "@i3cm\/lib"/);
  for (const end of ["assignees", "escalateTo", "concerns", "editor"]) {
    assert.match(types, new RegExp(`@weak\\s+${end}[!?]: Ref<`), end);
  }
  // the parent is a whole (the kernel refuses @weak on @partOf); the series links are dissolved
  // by the module with the deleter's rights; the trays' rooms are required ends
  for (const end of ["parent", "series", "current", "taskRoom", "watchRoom"]) {
    assert.doesNotMatch(types, new RegExp(`@weak[^;]*\\b${end}[!?]:`), end);
  }
  assert.equal((types.match(/@weak\b/g) ?? []).length, 4);
});

test("every type that requires tasks:Task carries @noClone, so it goes out with the task", () => {
  // a clone of another module's object leaves the task out; a facet of the task kept without it
  // would fail the clone (type.precondition)
  const types = stripComments(readFileSync(root + "i3cm/types/tasks.ts", "utf8"));
  const heads = [...types.matchAll(/((?:@\w+(?:\([^)]*\))?\s*)+)export class (\w+)/g)];
  const facets = heads.filter(([, decorators]) => /@requires(All)?\([^)]*\bTask\b[^)]*\)/.test(decorators));
  assert.ok(facets.length >= 3, "found the facets of a task");
  for (const [, decorators, name] of facets) {
    assert.match(decorators, /@noClone\b/, name);
    assert.doesNotMatch(decorators, /@keepOnClone\b/, name);
  }
});

test("a clone leaves out the run of a task, its series links, the marker, the escalation and trays", () => {
  const types = stripComments(readFileSync(root + "i3cm/types/tasks.ts", "utf8"));
  assert.match(types, /import \{[^}]*\bnoClone\b[^}]*\} from "@i3cm\/lib"/);
  for (const a of ["doneAt", "advancedAt", "escalatedAt"]) {
    assert.match(types, new RegExp(`@noClone\\s+${a}\\?: DateTime;`), a);
  }
  for (const end of ["series", "current"]) {
    assert.match(types, new RegExp(`@noClone\\s+${end}\\?: Ref<Task,`), end);
  }
  // the facets carry the type-level marker, deadlines too: a clone carries no deadline
  for (const t of ["Deadline", "Open", "Escalation", "Tray"]) {
    assert.match(types, new RegExp(`@requires\\([A-Za-z]+\\)[^\\n]*@noClone\\s*export class ${t}\\b`), t);
  }
  // a task is left out when another module's object it hangs at is cloned
  assert.match(types, /@ns\("tasks"\)(\s*@(defaultView\(\{[\s\S]*?\}\)|iconWeight\(\d+\)))*\s*@noClone\s*export class Task\b/);
  // never on a part's link to its whole: a cloned subtask hangs at the clone of its whole
  assert.doesNotMatch(types, /@noClone[^;]*\bparent\?/);
  // nothing the module needs on a task to be created is left out
  assert.doesNotMatch(types, /@noClone\s+\w+!:/);
});

test("tasks:Escalation records an escalation without references and goes with its task", () => {
  const types = stripComments(readFileSync(root + "i3cm/types/tasks.ts", "utf8"));
  const m = types.match(/@ns\("tasks"\)\s*@requires\(Task\)\s*@movesWithHost\s*@noClone\s*export class Escalation \{([^}]*)\}/);
  assert.ok(m, "tasks:Escalation is a facet of tasks:Task that moves with it");
  assert.match(m[1], /\bescalationAt!: DateTime;/);
  assert.match(m[1], /\bescalationTargets\?: string\[\];/);
  assert.match(m[1], /\bescalationReason!: Enum<"overdue" \| "reminder">;/);
  // the targets are text: a record of an escalation holds nobody back from being deleted
  assert.doesNotMatch(m[1], /Ref</);
  assert.doesNotMatch(types, /@noFreeze\s*(@\w+\s*)*export class Escalation/);
  // only the module's account attaches it; workers delete it with the task, readers read it
  const profiles = block(moduleTs, "profiles");
  const rights = (name) => profiles.match(new RegExp(`name:\\s*"${name}"[\\s\\S]*?\\] \\},`))[0];
  const withType = (p) => [...rights(p).matchAll(/\{[^{}]*"tasks:Escalation"[^{}]*\}/g)].map((x) => x[0]).join(" ");
  assert.match(withType("system"), /"create"/);
  assert.match(withType("reader"), /"read"/);
  assert.doesNotMatch(withType("worker"), /"create"/);
  assert.match(withType("worker"), /"delete"/);
});

test("the view of escalated tasks reads both forms", () => {
  const aspects = stripComments(readFileSync(root + "i3cm/aspects/tasks.ts", "utf8"));
  const escalated = aspects.match(/export const escalated = aspect\("escalated", \{[\s\S]*?\}\);/);
  assert.ok(escalated, "the aspect escalated is declared");
  assert.match(escalated[0], /escalatedAt\.exists\(\) or escalationAt\.exists\(\)/);
});

/** The attribute and reference-end names of each class in i3cm/types/tasks.ts, with the classes
 *  it extends and the host it requires. Reverse ends (`Ref<T, "name">`) count for the target. */
function typeNames() {
  const code = stripComments(readFileSync(root + "i3cm/types/tasks.ts", "utf8"));
  const types = new Map();
  for (const m of code.matchAll(/((?:@\w+(?:\([^)]*\))?\s*)*)export class (\w+)(?:\s+extends\s+(\w+))?\s*\{([^}]*)\}/g)) {
    const names = new Set();
    for (const a of m[4].matchAll(/^\s*(?:@\w+(?:\([^)]*\))?\s+)*(\w+)[!?]?\s*:/gm)) names.add(a[1]);
    const requires = /@requires\((\w+)\)/.exec(m[1]);
    types.set(m[2], { names, supertype: m[3], host: requires && requires[1] });
  }
  for (const m of code.matchAll(/Ref<(\w+),\s*"(\w+)"/g)) {
    if (types.has(m[1])) types.get(m[1]).names.add(m[2]);
  }
  return types;
}

test("node attributes name only names of the node's type, its supertypes or its host", () => {
  const types = typeNames();
  const reachable = (t, seen = new Set()) => {
    const d = types.get(t);
    if (!d || seen.has(t)) return seen;
    seen.add(t);
    for (const next of [d.supertype, d.host]) if (next) reachable(next, seen);
    return seen;
  };
  const known = (t) => new Set([...reachable(t)].flatMap((x) => [...types.get(x).names]));
  const aspects = stripComments(readFileSync(root + "i3cm/aspects/tasks.ts", "utf8"));
  const nodes = { taskNode: "Task", deadlineNode: "Deadline" };
  for (const [node, type] of Object.entries(nodes)) {
    const m = aspects.match(new RegExp(`const ${node} = \\{\\s*attributes:\\s*\\{([^}]*)\\}`));
    assert.ok(m, `${node} declares attributes`);
    const names = known(type);
    for (const a of m[1].matchAll(/\w+:\s*"([^"]+)"/g)) {
      const first = a[1].split(".")[0];
      assert.ok(first.startsWith("_") || names.has(first), `${node}: ${a[1]} starts with a name tasks:${type} does not have`);
    }
  }
  // an attachable facet's attributes are filters only, never node paths
  assert.ok(!known("Task").has("escalationAt"));
  assert.ok(known("Deadline").has("status"));
});

test("closed trees are frozen hourly by the module's account, with freeze only on the module's own types", () => {
  const schedules = /^export\s+const\s+schedules\b.*$/m.exec(stripComments(moduleTs))[0];
  assert.match(schedules, /\{\s*op:\s*"freezeClosed",\s*rrule:\s*"FREQ=HOURLY"\s*\}/);
  const profiles = block(moduleTs, "profiles");
  const rights = (name) => profiles.match(new RegExp(`name:\\s*"${name}"[\\s\\S]*?\\] \\},`))[0];
  const freeze = [...rights("system").matchAll(/\{[^{}]*"freeze"[^{}]*\}/g)].map((m) => m[0]);
  assert.equal(freeze.length, 2);
  // a right on the room alone, only at the module's rooms; the code freezes only closed trees
  for (const [i, room] of ["tasks", "tasks-trays"].entries()) {
    assert.match(freeze[i], new RegExp(`art:\\s*\\["delete", "freeze"\\],\\s*(types:\\s*\\["\\*"\\],\\s*)?room:\\s*"${room}"`));
  }
  // nobody else is given freeze by this module
  for (const name of ["reader", "worker", ...ROOMLESS]) assert.doesNotMatch(rights(name), /"freeze"/, name);
});

test("the candidates of freezeClosed are the named filter freezeCandidates, worded as the code's FREEZE_WHERE", () => {
  const lib = readFileSync(root + "ops/logic/src/lib.rs", "utf8");
  const where = /pub const FREEZE_WHERE: &str =\s*"([^"]+)";/.exec(lib)[1];
  assert.match(lib, /pub const FREEZE_FILTER: &str = "@tasks:freezeCandidates";/);
  const filters = block(moduleTs, "filters");
  const m = /freezeCandidates:\s*\{\s*type:\s*"tasks:Task",\s*where:\s*"([^"]+)"\s*\}/.exec(filters);
  assert.ok(m, "freezeCandidates is declared on tasks:Task");
  assert.equal(m[1], where);
  // a filter with time and reference paths serves no events: no hook binds it
  assert.doesNotMatch(block(moduleTs, "hooks"), /@freezeCandidates|@tasks:freezeCandidates/);
});

test("deleting a task runs onTaskDelete before and after the delete", () => {
  const hooks = block(moduleTs, "hooks");
  assert.match(entries(moduleTs, "operations").get("onTaskDelete"), /impersonates:\s*\["system"\]/);
  assert.match(hooks, /\{\s*type:\s*"tasks:Task",\s*on:\s*"delete",\s*phase:\s*"after",\s*op:\s*"onTaskDelete"\s*\}/);
});

test("delete on the room alone and freeze are given only at the module's rooms, never at root; workers delete only at tasks", () => {
  const profiles = block(moduleTs, "profiles");
  const rights = (name) => [...profiles.match(new RegExp(`name:\\s*"${name}"[\\s\\S]*?\\] \\},`))[0].matchAll(/\{\s*sign:[^{}]*\}/g)].map((m) => m[0]);
  for (const name of ["reader", "worker", ...ROOMLESS, "system"]) {
    for (const r of rights(name)) {
      if (/"freeze"/.test(r)) assert.match(r, /room:\s*"tasks(-trays)?"/, `${name}: ${r}`);
      // the holder's own absences are the one delete at the room of a seat (its own tray)
      const ownAbsences = name === "absenceOwner" && /types:\s*\["tasks:Absence"\]/.test(r);
      if (name !== "system" && !ownAbsences && /"delete"/.test(r)) assert.match(r, /room:\s*"tasks"/, `${name}: ${r}`);
      // a right without types is a right on the room: never at root
      if (!/types:/.test(r) || (/types:\s*\["\*"\]/.test(r) && !/"place"/.test(r))) assert.match(r, /room:\s*"tasks(-trays)?"/, `${name}: ${r}`);
    }
  }
  // the worker deletes on the room at tasks, and its four types there to detach them
  assert.ok(rights("worker").some((r) => /art:\s*\["delete"\],\s*(types:\s*\["\*"\],\s*)?room:\s*"tasks"/.test(r)));
  assert.ok(rights("worker").some((r) => /art:\s*\["delete"\]/.test(r) && r.includes(`room: "tasks"`) && /"tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"/.test(r)));
  assert.ok(!rights("worker").some((r) => r.includes(`room: "tasks-trays"`)));
  // the module's account attaches and detaches the marker and the record at tasks in any room
  assert.ok(rights("system").some((r) => /art:\s*\["create", "delete"\],\s*types:\s*\["tasks:Open", "tasks:Escalation"\],\s*room:\s*"root"/.test(r)));
});

test("tasks:Task has a default view with checked icons, views of the module and texts in both languages", () => {
  const types = stripComments(readFileSync(root + "i3cm/types/tasks.ts", "utf8"));
  assert.match(types, /import \{[^}]*\bsearchable\b[^}]*\bdefaultView\b[^}]*\biconWeight\b[^}]*\} from "@i3cm\/lib"/);
  const head = types.match(/@ns\("tasks"\)\s*@defaultView\((\{[\s\S]*?\})\)\s*@iconWeight\((\d+)\)\s*@noClone\s*export class Task\b/);
  assert.ok(head, "@defaultView and @iconWeight on tasks:Task");
  const def = head[1];
  const weight = Number(head[2]);
  assert.equal(weight, 0, "the lowest icon weight, so a host type with a weight comes first");
  // only the fields the kernel knows; no provider: the attributes suffice
  const fields = [...def.matchAll(/^\s*(\w+):/gm)].map((m) => m[1]);
  assert.deepEqual(fields, ["icon", "iconRule", "views"]);
  const icon = def.match(/icon:\s*"([^"]+)"/)[1];
  const rule = def.match(/iconRule:\s*\{\s*attr:\s*"status",\s*map:\s*\{([^}]*)\}/);
  assert.ok(rule, "the icon follows the status");
  const ruleMap = Object.fromEntries([...rule[1].matchAll(/(\w+):\s*"([^"]+)"/g)].map((m) => [m[1], m[2]]));
  const statuses = types.match(/status!: Enum<([^>]+)>/)[1].match(/"([^"]+)"/g).map((v) => v.slice(1, -1));
  for (const k of Object.keys(ruleMap)) assert.ok(statuses.includes(k), `iconRule key ${k} is a status`);
  // every icon named is a plain vector file of i3cm/ui/icons/ in currentColor
  for (const file of [icon, ...Object.values(ruleMap)]) checkIcon(file);
  // views: aspects of the module whose entry type is tasks:Task, each once
  const aspects = stripComments(readFileSync(root + "i3cm/aspects/tasks.ts", "utf8"));
  const views = def.match(/views:\s*\[([^\]]*)\]/)[1].match(/"([^"]+)"/g).map((v) => v.slice(1, -1));
  assert.ok(views.length > 0);
  assert.equal(new Set(views).size, views.length, "each view once");
  for (const v of views) {
    const [ns, name] = v.split(":");
    assert.equal(ns, "tasks");
    assert.match(aspects, new RegExp(`aspect\\("${name}",\\s*\\{\\s*entry:\\s*\\{\\s*type:\\s*"tasks:Task"`), v);
  }
  // full text: subject, description, waitingFor; the facets stay without a default view
  assert.match(types, /@indexed @searchable\("A"\) subject!: string;/);
  assert.match(types, /@searchable\("C"\) description\?: Text</);
  assert.match(types, /@searchable\("D"\) waitingFor\?: string;/);
  assert.equal((types.match(/@defaultView\(/g) || []).length, 1, "only tasks:Task has a default view");
  // the name stays the subject; the view description in both languages, with every status
  for (const lang of ["de", "en"]) {
    const ftl = readFileSync(root + `i3cm/i18n/${lang}.ftl`, "utf8");
    assert.match(ftl, /^tasks-Task-name = \{ \$subject \}$/m, lang);
    const msg = ftl.match(/^tasks-Task--view-description = [^\n]*(\n[ \t]+[^\n]*)*/m);
    assert.ok(msg, `${lang}: tasks-Task--view-description`);
    for (const st of statuses) assert.match(msg[0], new RegExp(`\\[${st}\\]`), `${lang}: ${st}`);
    assert.equal((msg[0].match(/^\s*\*\[/gm) || []).length, 1, `${lang}: one default variant`);
  }
  // the versions in the package and the docs agree
  const version = stripComments(moduleTs).match(/version:\s*"([^"]+)"/)[1];
  assert.match(readFileSync(root + "CHANGELOG.md", "utf8"), new RegExp(`^## ${version.replace(/\./g, "\\.")} `, "m"));
});

/** A file of i3cm/ui/icons/ that the kernel's allowlist accepts: plain vector SVG in currentColor,
 *  without style, handlers, references or text, at most 32 KiB. */
function checkIcon(file) {
  const allowed = new Set(["svg", "g", "path", "circle", "ellipse", "line", "polyline", "polygon", "rect", "title", "desc"]);
  assert.match(file, /^[A-Za-z0-9._-]+\.svg$/);
  const svg = readFileSync(root + "i3cm/ui/icons/" + file, "utf8");
  assert.ok(Buffer.byteLength(svg) <= 32 * 1024, `${file} at most 32 KiB`);
  assert.match(svg, /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg"[^>]*>/, `${file}: svg root`);
  for (const m of svg.matchAll(/<\/?([A-Za-z:]+)/g)) assert.ok(allowed.has(m[1]), `${file}: element ${m[1]}`);
  assert.doesNotMatch(svg, /\bstyle\b|\bon\w+=|<!|href|url\(/, `${file}: no style, handlers, DOCTYPE or references`);
  for (const m of svg.matchAll(/\b(?:fill|stroke|color|stop-color)="([^"]*)"/g)) {
    assert.ok(["currentColor", "none"].includes(m[1]), `${file}: colour ${m[1]}`);
  }
  assert.doesNotMatch(svg.replace(/<[^>]*>/g, ""), /\S/, `${file}: no text`);
}

test("the work page main has a checked icon, its template and a title in both languages", () => {
  const pages = block(moduleTs, "pages");
  const defs = [...pages.matchAll(/\{\s*name:\s*"([^"]+)"([^}]*)\}/g)];
  assert.equal(defs.length, 1, "one page");
  const [, name, rest] = defs[0];
  assert.equal(name, "main");
  assert.match(rest, /level:\s*"work"/);
  assert.match(rest, /title:\s*"[^"]+"/);
  assert.doesNotMatch(rest, /requires/, "no requires: listed for everyone who sees the module");
  const icon = rest.match(/icon:\s*"([^"]+)"/);
  assert.ok(icon, "a work page needs an icon");
  checkIcon(icon[1]);
  const keyMatch = rest.match(/titleKey:\s*"([^"]+)"/);
  assert.ok(keyMatch, "the work page has a titleKey");
  const key = keyMatch[1];
  assert.match(key, /^[a-z0-9-]+$/, "a plain message key");
  for (const lang of ["de", "en"]) {
    const ftl = readFileSync(root + `i3cm/i18n/${lang}.ftl`, "utf8");
    assert.match(ftl, new RegExp(`^${key} = \\S`, "m"), `${lang}: ${key}`);
  }
  // the page main is the template without data-name, with the same title and key
  const html = readFileSync(root + "i3cm/ui/tasks.html", "utf8");
  const tpl = [...html.matchAll(/<template data-page="tasks"([^>]*)>/g)];
  assert.equal(tpl.length, 1, "one page template");
  assert.doesNotMatch(tpl[0][1], /data-name=/);
  assert.match(tpl[0][1], new RegExp(`data-title-key="${key}"`));
  assert.match(tpl[0][1], new RegExp(`data-title="${rest.match(/title:\s*"([^"]+)"/)[1]}"`));
  assert.match(stripComments(moduleTs), /import type \{[^}]*\bPageDef\b[^}]*\} from "@i3cm\/lib"/);
});

test("the calendar page shows every view of the module below the calendar", () => {
  const html = readFileSync(root + "i3cm/ui/tasks.html", "utf8");
  const page = html.match(/<template data-page="tasks"[^>]*>([\s\S]*?)<\/template>/)[1];
  const trees = [...page.matchAll(/<base-aspect-tree\b([^>]*)>/g)];
  assert.equal(trees.length, 1, "one view tree on the page");
  assert.ok(page.indexOf("<tasks-calendar") < trees[0].index, "the views stand below the calendar");
  assert.match(trees[0][1], /detail="pane"/);
  assert.match(trees[0][1], /switch="tabs"/, "the views as tabs");
  const shown = trees[0][1].match(/aspect="([^"]+)"/)[1].split(/\s+/);
  const declared = [...readFileSync(root + "i3cm/aspects/tasks.ts", "utf8").matchAll(/aspect\("([A-Za-z]+)"/g)].map((m) => `tasks:${m[1]}`);
  assert.deepEqual([...shown].sort(), [...declared].sort(), "every view, each once");
  assert.deepEqual(shown.slice(0, 8), ["tasks:mine", "tasks:due", "tasks:upcoming", "tasks:overdue",
    "tasks:deadlines", "tasks:deadlineReminders", "tasks:resubmissions", "tasks:followUps"]);
});
