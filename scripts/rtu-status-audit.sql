-- Mapping value -> event (open/close/...) setiap tag status DNP3 di scada.tag, untuk dicocokkan dengan konvensi simulator.
SELECT
  d.id_rtu,
  d.ioa,
  d.tag,
  string_agg(DISTINCT t.value::text || '=' || lower(t.tag_name), ', ') AS states,
  count(DISTINCT t.value::text || '=' || lower(t.tag_name)) > count(DISTINCT t.value::text) AS conflict
FROM public.master_datapoints d
JOIN scada.tag t ON t.tag = d.tag AND t.tag_type = 1 AND t.value IS NOT NULL AND t.tag_name IS NOT NULL
WHERE upper(d.protocol) = 'DNP3'
  AND NOT d.is_deleted
  AND d.ioa >= 10
GROUP BY d.id_rtu, d.ioa, d.tag
ORDER BY d.id_rtu, d.ioa;
