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

test("every right names a room", () => {
  const rights = [...block(moduleTs, "profiles").matchAll(/\{\s*sign:[^{}]*\}/g)].map((m) => m[0]);
  assert.ok(rights.length > 0);
  for (const r of rights) assert.match(r, /room:\s*"[^"]+"/, r);
});

test("workers neither place nor remove", () => {
  const worker = block(moduleTs, "profiles").match(/name:\s*"worker"[\s\S]*?\] \},/);
  assert.ok(worker, "the profile worker is declared");
  assert.doesNotMatch(worker[0], /"place"|"remove"/);
});

test("assignee and escalation act only at tasks-trays", () => {
  const profiles = block(moduleTs, "profiles");
  for (const name of ["assignee", "escalation"]) {
    const p = profiles.match(new RegExp(`name:\\s*"${name}"[\\s\\S]*?\\] \\},`));
    assert.ok(p, `the profile ${name} is declared`);
    const rooms = [...p[0].matchAll(/room:\s*"([^"]+)"/g)].map((m) => m[1]);
    assert.deepEqual([...new Set(rooms)], ["tasks-trays"], name);
  }
});

test("every operation a hook runs is for hooks only, only onTaskStep, onTaskDelete, escalate and freezeClosed impersonate, none is a data source, setParent, trayRooms and hasParent are not declared", () => {
  const ops = entries(moduleTs, "operations");
  // whatever a hook or a lifecycle hook names, and nothing a schedule names
  const hooked = new Set([...stripComments(moduleTs).matchAll(/\bop:\s*"([^"]+)"/g)].map((m) => m[1]));
  const schedules = /^export\s+const\s+schedules\b.*$/m.exec(stripComments(moduleTs));
  assert.ok(schedules, "module.ts declares schedules");
  const scheduled = new Set([...schedules[0].matchAll(/\bop:\s*"([^"]+)"/g)].map((m) => m[1]));
  assert.ok(scheduled.has("escalate"), "the schedule runs escalate");
  assert.ok(scheduled.has("freezeClosed"), "the schedule runs freezeClosed");
  for (const name of scheduled) hooked.delete(name);
  for (const name of ["onTaskStep", "checkTasks", "onSeriesStart", "onSeriesEnd", "unlinkRoleSeries", "markOpenTasks", "migrateEscalations", "onTaskDelete"]) {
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
  // escalate and freezeClosed only tell whether they run as the module's account
  for (const name of ["escalate", "freezeClosed"]) {
    assert.match(ops.get(name), /impersonates:\s*\["system"\]/, name);
    assert.doesNotMatch(ops.get(name), /\bhookOnly\b/, name);
  }
  for (const [name, def] of ops) {
    if (!["onTaskStep", "onTaskDelete", "escalate", "freezeClosed"].includes(name)) assert.doesNotMatch(def, /\bimpersonates\b/, name);
  }
  for (const name of ["onDone", "checkRule"]) assert.equal(ops.has(name), false, `${name} is gone`);
  assert.doesNotMatch(block(moduleTs, "operations"), /\bdataSource\b/);
  for (const name of ["setParent", "trayRooms", "hasParent"]) {
    assert.equal(ops.has(name), false, `${name} is not declared`);
    assert.doesNotMatch(block(moduleTs, "operations"), new RegExp(name));
  }
});

test("the module's account reads no rooms", () => {
  const system = block(moduleTs, "profiles").match(/name:\s*"system"[\s\S]*?\] \},/);
  assert.ok(system, "the profile system is declared");
  // onTaskStep tells a module's carrier by base:Registered, read as the carrier of tasks
  assert.match(system[0], /"base:Registered"/);
  assert.doesNotMatch(system[0], /"base:Room"/);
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

test("one hook runs after every step of a task, before an update and a detach, at the end of the order, none at commit", () => {
  const hooks = block(moduleTs, "hooks");
  for (const on of ["create", "update", "attach", "detach"]) {
    assert.match(
      hooks,
      new RegExp(`\\{\\s*type:\\s*"tasks:Task",\\s*on:\\s*"${on}",\\s*phase:\\s*"after",\\s*op:\\s*"onTaskStep"\\s*\\}`),
      on,
    );
  }
  for (const end of ["parent", "subtasks"]) {
    assert.match(
      hooks,
      new RegExp(`on:\\s*"link",\\s*end:\\s*"${end}",\\s*phase:\\s*"after",\\s*op:\\s*"onTaskStep"`),
      end,
    );
  }
  assert.match(
    hooks,
    /\{\s*type:\s*"tasks:Task",\s*phase:\s*"transaction",\s*on:\s*\[[^\]]*"part"[^\]]*\],\s*op:\s*"checkTasks"\s*\}/,
  );
  assert.doesNotMatch(hooks, /phase:\s*"commit"/);
  // the only `before` hooks: the checks on the state before an update, a detach and a delete
  const before = [...hooks.matchAll(/\{[^{}]*phase:\s*"before"[^{}]*\}/g)].map((m) => m[0]);
  assert.equal(before.length, 3);
  assert.match(before[2], /type:\s*"tasks:Task",\s*on:\s*"delete",\s*phase:\s*"before",\s*op:\s*"onTaskDelete"/);
  for (const [i, on] of ["update", "detach"].entries()) {
    assert.match(before[i], new RegExp(`type:\\s*"tasks:Task",\\s*on:\\s*"${on}",\\s*phase:\\s*"before",\\s*op:\\s*"onTaskStep"`));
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
    assert.deepEqual(order, ["unlinkRoleSeries", "markOpenTasks", "migrateEscalations"], on);
  }
});

test("the module needs kernel 0.13.0-beta.1 and its features clone and blockers", () => {
  assert.match(stripComments(moduleTs), /minKernel:\s*"0\.13\.0-beta\.1"/);
  assert.match(stripComments(moduleTs), /kernelFeatures:\s*\["clone",\s*"blockers"\]/);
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
  // the facets carry the type-level marker; deadlines come along with their task
  for (const t of ["Open", "Escalation", "Tray"]) {
    assert.match(types, new RegExp(`@requires\\([A-Za-z]+\\)[^\\n]*@noClone\\s*export class ${t}\\b`), t);
  }
  // a task is left out when another module's object it hangs at is cloned
  assert.match(types, /@ns\("tasks"\)\s*@noClone\s*export class Task\b/);
  assert.doesNotMatch(types, /@noClone\s*export class Deadline\b/);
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
  for (const [i, room] of ["tasks", "tasks-trays"].entries()) {
    assert.match(freeze[i], new RegExp(`art:\\s*\\["freeze"\\],\\s*types:\\s*\\["tasks:Task", "tasks:Deadline", "tasks:Escalation"\\],\\s*room:\\s*"${room}"`));
  }
  // nobody else is given freeze by this module
  for (const name of ["reader", "worker", "assignee", "escalation"]) assert.doesNotMatch(rights(name), /"freeze"/, name);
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

test("delete of the workers and freeze are given only at the module's rooms, never at root", () => {
  const profiles = block(moduleTs, "profiles");
  const rights = (name) => [...profiles.match(new RegExp(`name:\\s*"${name}"[\\s\\S]*?\\] \\},`))[0].matchAll(/\{\s*sign:[^{}]*\}/g)].map((m) => m[0]);
  for (const name of ["reader", "worker", "assignee", "escalation", "system"]) {
    for (const r of rights(name)) {
      if (/"freeze"/.test(r)) assert.match(r, /room:\s*"tasks(-trays)?"/, `${name}: ${r}`);
      if (name !== "system" && /"delete"/.test(r)) assert.match(r, /room:\s*"tasks(-trays)?"/, `${name}: ${r}`);
    }
  }
  // the worker deletes all four types in both rooms
  for (const room of ["tasks", "tasks-trays"]) {
    assert.ok(rights("worker").some((r) => /art:\s*\["delete"\]/.test(r) && r.includes(`room: "${room}"`) && /"tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"/.test(r)), room);
  }
  // the module's account attaches and detaches the marker and the record at tasks in any room
  assert.ok(rights("system").some((r) => /art:\s*\["create", "delete"\],\s*types:\s*\["tasks:Open", "tasks:Escalation"\],\s*room:\s*"root"/.test(r)));
});
