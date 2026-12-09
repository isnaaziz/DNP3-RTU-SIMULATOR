#!/bin/bash
# Deploy satu pod simulator per file di scripts/rtu/ (urut id_rtu): pod ke-N memuat file ke-N.
set -euo pipefail
cd "$(dirname "$0")/.."

NAMESPACE="${NAMESPACE:-simulator-dnp3}"
STS="simulator-rtu-dnp3-sts"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir "$WORK/seed"

FILES=(scripts/rtu/*.json)
# "83010007_GH-Semangga.json" -> "gh-semangga-83010007" (nama Service: huruf kecil, a-z0-9-, <= 63, diawali huruf)
svc_name() {
  local base id loc
  base="$(basename "$1" .json)"
  id="${base%%_*}"
  loc="$(echo "${base#*_}" | tr 'A-Z' 'a-z' | sed 's/[^a-z0-9]\{1,\}/-/g; s/^-*//; s/-*$//')"
  [[ "$loc" =~ ^[a-z] ]] || loc="rtu-$loc"
  echo "${loc:0:$((62 - ${#id}))}-$id" | sed 's/--*/-/g'
}

SERVICES=()
for i in "${!FILES[@]}"; do
  pod="$STS-$i"
  svc="$(svc_name "${FILES[$i]}")"
  SERVICES+=("$svc")
  python3 -I -c "import json,sys; json.dump(json.load(open(sys.argv[1])), open(sys.argv[2], 'w'), separators=(',', ':'))" "${FILES[$i]}" "$WORK/seed/$pod.json"
  cat >> "$WORK/services.yaml" <<EOF
---
apiVersion: v1
kind: Service
metadata:
  name: $svc
  namespace: $NAMESPACE
  labels:
    app: $STS
    role: rtu
spec:
  type: NodePort
  selector:
    statefulset.kubernetes.io/pod-name: $pod
  ports:
    - name: http
      port: 44015
      targetPort: http
    - name: dnp3
      port: 20000
      targetPort: dnp3
EOF
done

kubectl get namespace "$NAMESPACE" >/dev/null 2>&1 || kubectl create namespace "$NAMESPACE"
# server-side: ConfigMap ini terlalu besar untuk anotasi last-applied milik apply biasa.
kubectl -n "$NAMESPACE" create configmap simulator-rtu-dnp3-seed --from-file="$WORK/seed" --dry-run=client -o yaml \
  | kubectl apply --server-side --force-conflicts -f -
sed "s|replicas: .*|replicas: ${#FILES[@]}|" k8s/simulator-rtu-dnp3-statefulset.yaml | kubectl apply -f -
kubectl apply -f "$WORK/services.yaml"
# Hapus Service per-RTU yang sudah tidak ada di daftar (RTU dihapus atau nama lama sts-N).
kubectl -n "$NAMESPACE" get svc -l app="$STS" -o name | sed 's|service/||' \
  | grep -vxF -e "$STS" "${SERVICES[@]/#/-e}" \
  | xargs -r kubectl -n "$NAMESPACE" delete svc
# Pod lama hanya memuat seed saat data kosong, jadi buat ulang semua pod sekaligus
# (rollout restart StatefulSet mengganti satu per satu: 140 pod bisa makan 10-20 menit).
kubectl -n "$NAMESPACE" delete pod -l app="$STS" --wait=false

NODE_IP="$(kubectl get nodes -o jsonpath='{.items[0].status.addresses[?(@.type=="InternalIP")].address}')"
MAP="scripts/rtu-map.csv"
echo "service,pod,rtu,ui,dnp3_nodeport,dnp3_cluster" > "$MAP"
for i in "${!FILES[@]}"; do
  svc="${SERVICES[$i]}"
  ports="$(kubectl -n "$NAMESPACE" get svc "$svc" -o jsonpath='{.spec.ports[?(@.name=="http")].nodePort} {.spec.ports[?(@.name=="dnp3")].nodePort}')"
  read -r ui dnp3 <<< "$ports"
  echo "$svc,$STS-$i,$(basename "${FILES[$i]}" .json),http://$NODE_IP:$ui,$NODE_IP:$dnp3,$svc.$NAMESPACE.svc.cluster.local:20000" >> "$MAP"
done

echo "${#FILES[@]} RTU dideploy. Daftar pod -> RTU -> UI dan DNP3: $MAP"
