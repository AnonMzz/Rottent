#!/bin/bash
# Runs only inside the ephemeral guest. No virtual Ethernet device or NAT exists.
set -euo pipefail
umask 077
cd /run
fail() {
    printf '{"event":"fatal","reason":"%s"}\n' "$1"
    sleep .15
    exit 1
}
trap 'fail setup' ERR
trap 'trap - ERR; /bin/busybox poweroff -f' EXIT
echo 1 > /proc/sys/net/ipv6/conf/all/disable_ipv6
echo 1 > /proc/sys/net/ipv6/conf/default/disable_ipv6
[[ $(ls /sys/class/net) == lo && $(cat /proc/sys/net/ipv6/conf/all/disable_ipv6) == 1 ]] || fail setup
# Only OpenVPN and its privileged relay can use loopback. The torrent UID
# cannot contact the relay, even if a tracker supplies a loopback address.
nft -f - <<'RULES'
table ip rottent {
    chain outbound {
        type filter hook output priority 0; policy drop;
        oifname "lo" meta skuid 0 accept
        oifname "tun0" accept
    }
}
RULES
ip link set lo up
mount -t virtiofs -o nosuid,nodev,noexec downloads /downloads
owner=$(stat -c %u /downloads)
if [[ "$owner" == 0 ]]; then owner=1000; fi
[[ $owner =~ ^[1-9][0-9]*$ ]] || fail setup
read -r proto
[[ $proto == tcp || $proto == udp ]] || fail profile
read -r profile
printf '%s' "$profile" | base64 -d > client.ovpn
unset profile
read -r credentials
args=()
if [[ -n $credentials ]]; then
    printf '%s' "$credentials" | base64 -d > credentials
    args+=(--auth-user-pass /run/credentials)
fi
unset credentials
/bin/channel "$proto" </dev/null >/dev/null &
relay=$!
for ((i=0;i<100;i++)); do
    [[ -e relay-ready ]] && break
    kill -0 "$relay" || fail openvpn
    sleep .05
done
[[ -e relay-ready ]] || fail openvpn
transport=udp4
if [[ $proto == tcp ]]; then transport=tcp4-client; fi
openvpn --log /run/vpn.log --verb 3 --config /run/client.ovpn "${args[@]}" \
    --client --dev tun0 --proto "$transport" --remote 127.0.0.1 11940 --nobind \
    --remote-cert-tls server --disable-dco --route-nopull --route-noexec \
    --pull-filter ignore ping --pull-filter ignore ifconfig-ipv6 --pull-filter ignore tun-ipv6 \
    --script-security 1 --auth-nocache --auth-retry none --connect-retry-max 1 \
    --ping 10 --ping-exit 45 --remap-usr1 SIGTERM </dev/null >/dev/null 2>&1 &
vpn=$!
vpn_failure() {
    if grep -q 'AUTH_FAILED' vpn.log; then fail auth; fi
    if grep -q 'VERIFY ERROR' vpn.log; then fail cert; fi
    fail "$1"
}
for ((i=0;i<220;i++)); do
    if ! kill -0 "$vpn" 2>/dev/null; then vpn_failure openvpn; fi
    if grep -q 'Initialization Sequence Completed$' vpn.log 2>/dev/null &&
        ip -4 -o addr show dev tun0 scope global 2>/dev/null | grep -q ' inet '; then
        ip route replace default dev tun0
        ip -4 route get 1.1.1.1 | grep -q 'dev tun0' || fail dns
        setpriv --reuid="$owner" --regid="$owner" --clear-groups --no-new-privs \
            env -i PATH="$PATH" HOME=/tmp rottent-engine <&0 &
        engine=$!
        wait -n "$vpn" "$relay" "$engine" || true
        if ! kill -0 "$vpn" 2>/dev/null || ! kill -0 "$relay" 2>/dev/null; then vpn_failure disconnected; fi
        exit 0
    fi
    sleep .25
done
fail timeout
