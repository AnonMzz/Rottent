//go:build !linux

package main

import "rottent.local/session/cloud"

// This executable is only run inside the bundled Linux guest.
func directS3(uint64) cloud.Dialer { return nil }
