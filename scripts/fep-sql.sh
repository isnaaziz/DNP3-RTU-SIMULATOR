#!/bin/bash
# Tulis SQL UPDATE public.dnp3s ke ClusterIP Service per RTU (tetap selama Service tidak dihapus).
set -euo pipefail
cd "$(dirname "$0")/.."

NAMESPACE="${NAMESPACE:-simulator-dnp3}"
OUT="scripts/point-fep-to-simulator.sql"

# Nama Service diakhiri id_rtu, misalnya gh-semangga-83010007.
kubectl -n "$NAMESPACE" get svc -l role=rtu -o jsonpath='{range .items[*]}{.metadata.name} {.spec.clusterIP}{"\n"}{end}' \
  | sort \
  | awk '{ n = split($1, p, "-"); printf "UPDATE public.dnp3s SET tcp_server_ip = '\''%s'\'', tcp_port = 20000 WHERE id_rtu = %s AND NOT is_deleted; -- %s\n", $2, p[n], $1 }' \
  > "$OUT"

echo "$(wc -l < "$OUT") RTU ditulis ke $OUT"
