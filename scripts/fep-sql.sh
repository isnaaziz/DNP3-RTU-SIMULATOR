#!/bin/bash
# Tulis SQL UPDATE public.dnp3s ke IP Endpoint (IP pod) Service per RTU.
# IP pod berubah setiap pod dibuat ulang: jalankan ulang skrip ini + SQL-nya setelah setiap deploy.
set -euo pipefail
cd "$(dirname "$0")/.."

NAMESPACE="${NAMESPACE:-simulator-dnp3}"
OUT="scripts/point-fep-to-simulator.sql"

# Endpoints mewarisi label Service; nama diakhiri id_rtu, misalnya gh-semangga-83010007.
{
  echo "BEGIN;"
  kubectl -n "$NAMESPACE" get endpoints -l role=rtu -o jsonpath='{range .items[*]}{.metadata.name} {.subsets[0].addresses[0].ip}{"\n"}{end}' \
    | sort \
    | awk 'NF < 2 { print "-- " $1 ": pod belum ready, dilewati"; next }
           { n = split($1, p, "-"); printf "UPDATE public.dnp3s SET tcp_server_ip = '\''%s'\'', tcp_port = 20000 WHERE id_rtu = %s AND NOT is_deleted; -- %s\n", $2, p[n], $1 }'
  echo "COMMIT;"
} > "$OUT"

echo "$(grep -c '^UPDATE' "$OUT") RTU ditulis ke $OUT; belum ready: $(grep -c 'dilewati' "$OUT" || true)"
