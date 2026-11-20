package workspace

import (
	"strconv"
	"strings"
)

// modifiedKey recognizes CSI-u and xterm modifyOtherKeys. It leaves
// unrecognized sequences for the child and keeps key release events distinct.
func modifiedKey(s string) (code, mods, event int, ok bool) {
	body, ok := strings.CutPrefix(s, "\x1b[")
	if !ok || body == "" {
		return 0, 0, 0, false
	}
	params := strings.Split(body[:len(body)-1], ";")
	code, mods, event = 0, 1, 1
	var err error
	switch body[len(body)-1] {
	case 'u':
		key, _, _ := strings.Cut(params[0], ":")
		code, err = strconv.Atoi(key)
		if err != nil {
			return 0, 0, 0, false
		}
		if len(params) > 1 {
			modifier, kind, hasEvent := strings.Cut(params[1], ":")
			mods, err = strconv.Atoi(modifier)
			if err != nil {
				return 0, 0, 0, false
			}
			if hasEvent {
				event, err = strconv.Atoi(kind)
				if err != nil {
					return 0, 0, 0, false
				}
			}
		}
	case '~':
		if len(params) != 3 || params[0] != "27" {
			return 0, 0, 0, false
		}
		mods, err = strconv.Atoi(params[1])
		if err != nil {
			return 0, 0, 0, false
		}
		code, err = strconv.Atoi(params[2])
		if err != nil {
			return 0, 0, 0, false
		}
	default:
		return 0, 0, 0, false
	}
	if mods < 1 || event < 1 || event > 3 {
		return 0, 0, 0, false
	}
	return code, ((mods - 1) &^ 192) + 1, event, true // Ignore Caps Lock and Num Lock.
}
