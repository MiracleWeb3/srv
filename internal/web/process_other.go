//go:build !linux

package web

// The primary process group is signalled on all supported Unix platforms.
func killPTYJobs(int) {}
