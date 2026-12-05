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
for i in "${!FILES[@]}"; do
  pod="$STS-$i"
  python3 -I -c "import json,sys; json.dump(json.load(open(sys.argv[1])), open(sys.argv[2], 'w'), separators=(',', ':'))" "${FILES[$i]}" "$WORK/seed/$pod.json"
  cat >> "$WORK/services.yaml" <<EOF
---
apiVersion: v1
kind: Service
metadata:
  name: $pod
  namespace: $NAMESPACE
  labels:
    app: $STS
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
# Pod lama hanya memuat seed saat data kosong, jadi restart agar semua memuat isi terbaru.
kubectl -n "$NAMESPACE" rollout restart statefulset/"$STS"

NODE_IP="$(kubectl get nodes -o jsonpath='{.items[0].status.addresses[?(@.type=="InternalIP")].address}')"
MAP="scripts/rtu-map.csv"
echo "pod,rtu,ui,dnp3_nodeport,dnp3_cluster" > "$MAP"
for i in "${!FILES[@]}"; do
  pod="$STS-$i"
  ports="$(kubectl -n "$NAMESPACE" get svc "$pod" -o jsonpath='{.spec.ports[?(@.name=="http")].nodePort} {.spec.ports[?(@.name=="dnp3")].nodePort}')"
  read -r ui dnp3 <<< "$ports"
  echo "$pod,$(basename "${FILES[$i]}" .json),http://$NODE_IP:$ui,$NODE_IP:$dnp3,$pod.$STS.$NAMESPACE.svc.cluster.local:20000" >> "$MAP"
done

echo "${#FILES[@]} RTU dideploy. Daftar pod -> RTU -> UI dan DNP3: $MAP"
