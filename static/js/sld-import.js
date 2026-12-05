const KIND_BY_DIGIT = {
  1: "binary_input",
  2: "binary_output",
  3: "analog_input",
  5: "double_bit",
  6: "counter",
  8: "binary_output",
};

const UNITS = [
  [/^V/, "kV"],
  [/^I/, "A"],
  [/^P/, "MW"],
  [/^Q/, "MVAR"],
  [/^F$/, "Hz"],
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

const unitOf = (component) => UNITS.find(([pattern]) => pattern.test(component))?.[1] ?? "";

const point = (tag, value) => ({
  kind: tag.kind,
  index: tag.index,
  name: tag.name,
  unit: tag.kind === "analog_input" || tag.kind === "counter" ? unitOf(tag.component) : "",
  value: initialValue(tag.kind, value),
  flags: 1,
  class: 1,
});

function controls(outputs, statuses) {
  const groups = Map.groupBy(outputs, (tag) => tag.name);
  return [...groups.values()].flatMap((tags) => {
    const closes = (tag) => ["close", "on"].includes(tag.command);
    tags.sort((a, b) => closes(a) - closes(b) || a.index - b.index);
    const pairs = tags.length === 2 ? [[tags[0], tags[1]]] : tags.map((tag) => [tag, null]);
    return pairs.map(([open, close]) => {
      const status = statuses.find((s) => s.name === open.name && s.kind === "double_bit") ?? statuses.find((s) => s.name === open.name && s.kind === "binary_input");
      const closed = status ? (status.kind === "double_bit" ? status.value === 2 : status.value === 1) : false;
      const lr = statuses.find((s) => s.name.startsWith(`${open.name.split(" ")[0]} LR`));
      // Start in Remote (BI 1, DBI 1) so the master's commands are accepted right away.
      if (lr) lr.value = 1;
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
    return tag ? [{ ...tag, raw: row.tabular_value ?? row.value, command: row.command?.toLowerCase() }] : [];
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
