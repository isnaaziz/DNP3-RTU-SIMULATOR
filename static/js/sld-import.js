const KIND_BY_DIGIT = {
  1: "binary_input",
  2: "binary_output",
  3: "analog_input",
  5: "double_bit",
  6: "counter",
  8: "binary_output",
};

// [component pattern, unit, typical min, typical max] for a 20 kV feeder; first match wins.
const PROFILES = [
  [/FLT|^SEF$/, "A", 0, 0],
  [/^(I0|IN)$/, "A", 0, 5],
  [/^I/, "A", 80, 150],
  [/^V0$/, "kV", 0, 0.2],
  [/^(VAB|VBC|VCA|VRS|VST|VRT|V)$/, "kV", 19.8, 20.6],
  [/^V/, "kV", 11.4, 11.9],
  [/^PF$/, "", 0.85, 0.98],
  [/^P$/, "MW", 1, 3],
  [/^Q$/, "MVAR", 0.3, 1],
  [/^S$/, "MVA", 1, 3.2],
  [/^F$/, "Hz", 49.9, 50.1],
  [/^KWH$/, "kWh", 10000, 50000],
  [/^KVARH$/, "kVArh", 3000, 15000],
  [/^BTR/, "V", 24, 27],
];

export const isSldExport = (data) => Array.isArray(data?.data) && data.data.some((row) => row?.tag);

function parseTag(tag, ioaColumn) {
  const parts = String(tag).split("_");
  if (parts.length < 3) return null;
  const ioa = String(ioaColumn ?? parts.at(-1));
  if (!/^\d{2,}$/.test(ioa)) return null;
  const kind = KIND_BY_DIGIT[ioa[0]];
  const index = Number(ioa.slice(1));
  // FEP rebuilds the IOA as digit + index, so "2000" (index 0) would come back as "20".
  if (!kind || index > 65535 || String(index) !== ioa.slice(1)) return null;
  const kv = parts.findIndex((part, i) => i >= 2 && /^\d+$/.test(part));
  const [feeder, ...component] = kv > 0 && parts.length - kv >= 4 ? parts.slice(kv + 1, -1) : [parts.at(-3), parts.at(-2)];
  return { kind, index, component: component[0], name: `${feeder} ${component.join(" ")}` };
}

function initialValue(kind, raw) {
  const value = Number(raw);
  if (!Number.isFinite(value)) return kind === "double_bit" ? 2 : 0;
  if (kind === "double_bit") return [0, 1, 2, 3].includes(value) ? value : 3;
  if (kind === "binary_input" || kind === "binary_output") return value ? 1 : 0;
  if (kind === "counter") return Math.max(0, Math.floor(value));
  return value;
}

const profileOf = (tag) =>
  tag.kind === "analog_input" || tag.kind === "counter" ? PROFILES.find(([pattern]) => pattern.test(tag.component)) : null;

function typical(tag, value) {
  const profile = profileOf(tag);
  if (!profile || (value != null && Number.isFinite(Number(value)))) return value;
  const [, , min, max] = profile;
  return Math.round((min + Math.random() * (max - min)) * 100) / 100;
}

// "0=close, 1=open" (scada.tag mapping) -> [["0", "close"], ["1", "open"]]
const parseStates = (text) =>
  String(text ?? "")
    .split(",")
    .map((pair) => pair.trim().toLowerCase().replace("lokal", "local").split("="))
    .filter(([value, name]) => value !== "" && name);

const has = (tag, value, name) => tag.states.some(([v, n]) => v === value && n === name);
const named = (tag, ...names) => tag.states.some(([, n]) => names.includes(n));

// Simulator BI convention: 1 = close, 0 = local. Invert BI tags whose mapping says otherwise.
const inverted = (tag) =>
  tag.kind === "binary_input" &&
  (((has(tag, "1", "open") || has(tag, "0", "close")) && !has(tag, "1", "close")) ||
    // HMI reads conflicting L/R mappings ("0=local, 0=remote, 1=local, 1=remote") as 1 = local.
    has(tag, "1", "local") ||
    (has(tag, "0", "remote") && !has(tag, "0", "local")));

// Normal field state: CB closed, L/R remote, alarms off.
function normal(tag, invert) {
  if (named(tag, "local", "remote")) return tag.kind === "double_bit" ? 1 : invert ? 0 : 1;
  if (named(tag, "open", "close")) return tag.kind === "double_bit" ? 2 : invert ? 0 : 1;
  const off = tag.states.find(([, n]) => n === "off" || n === "in");
  return off ? Number(off[0]) : undefined;
}

function point(tag, value) {
  const invert = inverted(tag);
  return {
    kind: tag.kind,
    index: tag.index,
    name: tag.name,
    unit: profileOf(tag)?.[1] ?? "",
    value: initialValue(tag.kind, typical(tag, normal(tag, invert) ?? value)),
    flags: 1,
    class: 1,
    ...(invert && { invert }),
  };
}

function controls(outputs, statuses) {
  const groups = Map.groupBy(outputs, (tag) => tag.name);
  return [...groups.values()].flatMap((tags) => {
    const closes = (tag) => ["close", "on"].includes(tag.command);
    tags.sort((a, b) => closes(a) - closes(b) || a.index - b.index);
    const pairs = tags.length === 2 ? [[tags[0], tags[1]]] : tags.map((tag) => [tag, null]);
    return pairs.map(([open, close]) => {
      const status = statuses.find((s) => s.name === open.name && s.kind === "double_bit") ?? statuses.find((s) => s.name === open.name && s.kind === "binary_input");
      const closed = status ? (status.kind === "double_bit" ? status.value === 2 : (status.value === 1) !== Boolean(status.invert)) : false;
      const lr = statuses.find((s) => s.name.startsWith(`${open.name.split(" ")[0]} LR`));
      // Start in Remote so the master's commands are accepted right away.
      if (lr) lr.value = lr.kind === "binary_input" && lr.invert ? 0 : 1;
      return {
        ...point(open, closed ? 1 : 0),
        close_index: close?.index ?? null,
        lr: lr ? { kind: lr.kind, index: lr.index } : null,
        feedback: status ? { kind: status.kind, index: status.index, travel_ms: 2000 } : null,
      };
    });
  });
}

export function fromSld(data, settings) {
  const seen = new Set();
  const tags = data.data.flatMap((row) => {
    if (!row?.tag || seen.has(row.tag)) return [];
    seen.add(row.tag);
    const tag = parseTag(row.tag, row.ioa);
    return tag ? [{ ...tag, raw: row.tabular_value ?? row.value, command: row.command?.toLowerCase(), states: parseStates(row.states) }] : [];
  });

  const used = new Set();
  const unique = tags.filter((tag) => {
    const key = `${tag.kind}:${tag.index}`;
    if (used.has(key)) return false;
    used.add(key);
    return true;
  });

  const statuses = unique.filter((tag) => tag.kind !== "binary_output").map((tag) => point(tag, tag.raw));
  const outputs = unique.filter((tag) => tag.kind === "binary_output");
  return { settings, points: [...statuses, ...controls(outputs, statuses)] };
}
