set -eu
trap '/bin/busybox poweroff -f' EXIT
mkdir -p /keys
mount -t virtiofs -o ro,nosuid,nodev,noexec downloads /keys
ip link set lo up
read -r proto
server=udp4
if [[ $proto == tcp ]]; then server=tcp4-server; fi
openvpn --config /keys/server.conf --proto "$server" --local 127.0.0.1 --port 1194 --log /run/server.log </dev/null &
pid=$!
for ((i=0;i<100;i++)); do
    if ! kill -0 "$pid"; then cat /run/server.log >&2; exit 1; fi
    if ip addr show dev tun0 2>/dev/null | grep -q 'inet 10.44.0.1'; then
        /bin/s3fixture </dev/null >/dev/null 2>&1 &
        /bin/fixture "$proto"
        exit 0
    fi
    sleep .05
done
cat /run/server.log >&2
exit 1
