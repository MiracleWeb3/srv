//go:build !race

package workspace

func isWorkspaceRaceEnabled() bool { return false }
