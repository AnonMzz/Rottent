package main

import (
	"context"
	"encoding/binary"
	"net"
	"os"
	"time"

	"golang.org/x/sys/unix"
	"rottent.local/session/cloud"
)

// The guest has no general-purpose host network. The Mac accepts only a
// request number and forwards TLS to the endpoint from the UI's upload or video command.
type hostConn struct{ *os.File }

func (c hostConn) LocalAddr() net.Addr  { return &net.UnixAddr{Name: "guest", Net: "vsock"} }
func (c hostConn) RemoteAddr() net.Addr { return &net.UnixAddr{Name: "host", Net: "vsock"} }

func directS3(request uint64) cloud.Dialer {
	return func(ctx context.Context, _, _ string) (net.Conn, error) {
		if ctx.Err() != nil {
			return nil, ctx.Err()
		}
		fd, err := unix.Socket(unix.AF_VSOCK, unix.SOCK_STREAM|unix.SOCK_CLOEXEC, 0)
		if err != nil {
			return nil, err
		}
		if err = unix.SetsockoptTimeval(fd, unix.SOL_SOCKET, unix.SO_SNDTIMEO, &unix.Timeval{Sec: 5}); err == nil {
			err = unix.Connect(fd, &unix.SockaddrVM{CID: unix.VMADDR_CID_HOST, Port: 4102})
		}
		if err == nil {
			err = unix.SetNonblock(fd, true)
		}
		if err != nil {
			unix.Close(fd)
			return nil, err
		}
		conn := hostConn{os.NewFile(uintptr(fd), "s3-host")}
		if err = conn.SetWriteDeadline(time.Now().Add(5 * time.Second)); err == nil {
			err = binary.Write(conn, binary.BigEndian, request)
		}
		if err == nil {
			err = conn.SetWriteDeadline(time.Time{})
		}
		if err != nil {
			conn.Close()
			return nil, err
		}
		return conn, nil
	}
}
