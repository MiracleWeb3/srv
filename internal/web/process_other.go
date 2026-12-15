//go:build !linux && !windows

package web

// The primary process group is signalled on all supported Unix platforms.
func killPTYJobs(int) {}

func descendantPIDs(int) []int      { return nil }
func processFDTargets(int) []string { return nil }
