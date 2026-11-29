#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
LOADER_BIN="$ROOT_DIR/target/debug/xdp-veth-toy"
TMP_DIR="$(mktemp -d /tmp/xdp_demo.XXXXXX)"

cleanup() {
    local exit_code=$?
    sudo ip netns del svm_a 2>/dev/null || true
    sudo ip netns del svm_b 2>/dev/null || true
    sudo ip link del veth_a 2>/dev/null || true
    sudo ip link del veth_b 2>/dev/null || true
    rm -rf "$TMP_DIR" 2>/dev/null || true
    exit "$exit_code"
}
trap cleanup EXIT INT TERM

echo "[1/7] Building loader and eBPF..."
(cd "$ROOT_DIR" && cargo build)

echo "[2/7] Setting up namespaces and veth pair..."
sudo ip netns add svm_a
sudo ip netns add svm_b
sudo ip link add veth_a type veth peer name veth_b
sudo ip link set veth_a netns svm_a
sudo ip link set veth_b netns svm_b

sudo ip netns exec svm_a ip addr add 10.99.0.1/24 dev veth_a
sudo ip netns exec svm_b ip addr add 10.99.0.2/24 dev veth_b
sudo ip netns exec svm_a ip link set veth_a up
sudo ip netns exec svm_b ip link set veth_b up
sudo ip netns exec svm_a ip link set lo up
sudo ip netns exec svm_b ip link set lo up

echo "[3/7] Starting UDP sink in svm_b..."
sudo ip netns exec svm_b python3 "$SCRIPT_DIR/udp_sink.py" --duration 8 > "$TMP_DIR/sink.out" 2>&1 &
SINK_PID=$!

echo "[4/7] Starting XDP loader in svm_b..."
sudo ip netns exec svm_b "$LOADER_BIN" --iface veth_b --seconds 6 > "$TMP_DIR/loader.out" 2>&1 &
LOADER_PID=$!

# Give loader time to attach
sleep 1.5

echo "[5/7] Sending packets from svm_a to svm_b..."
sudo ip netns exec svm_a python3 -c '
import socket, time
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
for _ in range(5):
    s.sendto(b"payload-9000", ("10.99.0.2", 9000))
    time.sleep(0.05)
for _ in range(3):
    s.sendto(b"payload-9999", ("10.99.0.2", 9999))
    time.sleep(0.05)
s.close()
'

sudo ip netns exec svm_a ping -c 2 -W 1 10.99.0.2 > /dev/null

echo "[6/7] Waiting for loader and sink..."
wait "$LOADER_PID"
wait "$SINK_PID"

cat "$TMP_DIR/loader.out"
cat "$TMP_DIR/sink.out"

# Parse STATS line
STATS_LINE=$(grep "^STATS " "$TMP_DIR/loader.out" || true)
if [ -z "$STATS_LINE" ]; then
    echo "ERROR: STATS line missing from loader output"
    exit 1
fi

UDP_TOTAL=$(echo "$STATS_LINE" | sed -n 's/.*udp_total=\([0-9]*\).*/\1/p')
UDP_9000=$(echo "$STATS_LINE" | sed -n 's/.*udp_9000=\([0-9]*\).*/\1/p')
DROPPED_9999=$(echo "$STATS_LINE" | sed -n 's/.*dropped_9999=\([0-9]*\).*/\1/p')
NOT_UDP=$(echo "$STATS_LINE" | sed -n 's/.*not_udp=\([0-9]*\).*/\1/p')
MALFORMED=$(echo "$STATS_LINE" | sed -n 's/.*malformed=\([0-9]*\).*/\1/p')

SINK_9000=$(grep "^RECEIVED port=9000" "$TMP_DIR/sink.out" | sed -n 's/.*count=\([0-9]*\).*/\1/p')
SINK_9999=$(grep "^RECEIVED port=9999" "$TMP_DIR/sink.out" | sed -n 's/.*count=\([0-9]*\).*/\1/p')

echo "[7/7] Validating assertions..."

assert_eq() {
    local name="$1"
    local expected="$2"
    local actual="$3"
    if [ "$actual" -ne "$expected" ]; then
        echo "ASSERTION FAILED: $name expected $expected, found $actual"
        exit 1
    fi
}

assert_ge() {
    local name="$1"
    local min_val="$2"
    local actual="$3"
    if [ "$actual" -lt "$min_val" ]; then
        echo "ASSERTION FAILED: $name expected >= $min_val, found $actual"
        exit 1
    fi
}

assert_eq "udp_total" 8 "$UDP_TOTAL"
assert_eq "udp_9000" 5 "$UDP_9000"
assert_eq "dropped_9999" 3 "$DROPPED_9999"
assert_ge "not_udp" 2 "$NOT_UDP"
assert_eq "malformed" 0 "$MALFORMED"

assert_eq "sink port 9000" 5 "$SINK_9000"
assert_eq "sink port 9999" 0 "$SINK_9999"

echo "PASS"
