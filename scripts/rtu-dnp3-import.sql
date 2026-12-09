-- Satu baris per RTU DNP3; simpan isi kolom import_json sebagai rtu-<id_rtu>.json lalu Import di UI simulator.
SELECT
  r.id_rtu,
  r.loc_name_rtu,
  json_build_object(
    'settings', json_build_object(
      'bind_ip', '0.0.0.0',
      'port', 20000,
      'outstation_address', r.outstation_address,
      'master_address', r.master_address,
      'event_buffer', 200,
      'unsolicited', NOT coalesce(r.disable_unsolicited_at_statup, false),
      'tls', false
    ),
    'data', coalesce((
      SELECT json_agg(json_build_object(
        'tag', d.tag,
        'ioa', d.ioa,
        'command', (SELECT min(t.tag_name) FROM scada.tag t WHERE t.tag = d.tag AND t.tag_type = 2),
        'states', (SELECT string_agg(DISTINCT t.value::text || '=' || lower(t.tag_name), ', ') FROM scada.tag t
                   WHERE t.tag = d.tag AND t.tag_type = 1 AND t.value IS NOT NULL AND t.tag_name IS NOT NULL)
      ) ORDER BY d.ioa)
      FROM public.master_datapoints d
      WHERE d.id_rtu::text = r.id_rtu::text
        AND upper(d.protocol) = 'DNP3'
        AND NOT d.is_deleted
        AND d.tag IS NOT NULL
        AND d.ioa >= 10
    ), '[]'::json)
  )::text AS import_json
FROM public.dnp3s r
WHERE NOT r.is_deleted
ORDER BY r.id_rtu;
