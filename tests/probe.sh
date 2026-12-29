# A small, disposable filesystem in guest RAM produces a real ENOSPC
# without consuming the host's available disk space.
for target in /downloads/disk-test /downloads/mirror-test /downloads/.rottent-disk-test; do
    if [[ -d "$target" ]]; then
        mount -t tmpfs -o "size=128k,uid=$owner,mode=700,nosuid,nodev,noexec" tmpfs "$target"
    fi
done
(
    while [[ ! -e /downloads/cut-test ]]; do sleep .1; done
    ip link set tun0 down
    for target in 1.1.1.1/53 127.0.0.1/11940 127.0.0.1/53 192.0.2.1/443; do
        if setpriv --reuid="$owner" --regid="$owner" --clear-groups --no-new-privs \
            bash -c "echo test >/dev/udp/$target" 2>/dev/null; then exit 1; fi
    done
    echo blocked >/downloads/isolation
    kill -TERM "$vpn"
) &
