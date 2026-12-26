package nodeclient

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"net/url"
	"os"
	"runtime"
	"strings"
	"time"

	"srv.local/launcher/internal/config"
)

// JoinTarget represents a parsed invite/join link (either a legacy ?key= token
// or a one-time /join/<CODE> or srv://join?host=...&code=<CODE> invite).
type JoinTarget struct {
	BaseURL      string
	Token        string
	InviteCode   string
	DefaultAlias string
}

// ParseJoinTarget parses https://host/join/CODE, srv://join?host=...&code=CODE,
// or legacy https://host/?key=TOKEN links.
func ParseJoinTarget(raw string) (JoinTarget, error) {
	raw = strings.TrimSpace(raw)
	raw = strings.Trim(raw, `"'`)
	u, err := url.Parse(raw)
	if err != nil {
		return JoinTarget{}, errors.New("expected link like https://host/join/<CODE>, srv://join?host=...&code=<CODE>, or https://host/?key=<token>")
	}
	if strings.EqualFold(u.Scheme, "srv") {
		q := u.Query()
		host := strings.TrimSpace(q.Get("host"))
		code := strings.TrimSpace(q.Get("code"))
		tok := strings.TrimSpace(q.Get("key"))
		if host == "" {
			return JoinTarget{}, errors.New("srv://join link is missing host=")
		}
		scheme := "https"
		if strings.HasPrefix(host, "http://") {
			scheme = "http"
			host = strings.TrimPrefix(host, "http://")
		} else if strings.HasPrefix(host, "https://") {
			host = strings.TrimPrefix(host, "https://")
		}
		host = strings.TrimRight(host, "/")
		if code == "" && tok == "" {
			return JoinTarget{}, errors.New("srv://join link is missing code=")
		}
		return JoinTarget{
			BaseURL:      scheme + "://" + host,
			Token:        tok,
			InviteCode:   code,
			DefaultAlias: DeriveAlias(host),
		}, nil
	}
	if u.Host == "" || (u.Scheme != "https" && u.Scheme != "http") {
		return JoinTarget{}, errors.New("expected link like https://host/join/<CODE> or https://host/?key=<token>")
	}
	baseURL := u.Scheme + "://" + u.Host
	defaultAlias := DeriveAlias(u.Hostname())
	// Check /join/<CODE> one-time invite path first.
	trimmedPath := strings.Trim(u.Path, "/")
	if rest, ok := strings.CutPrefix(trimmedPath, "join/"); ok && rest != "" && !strings.Contains(rest, "/") {
		return JoinTarget{
			BaseURL:      baseURL,
			InviteCode:   strings.TrimSpace(rest),
			DefaultAlias: defaultAlias,
		}, nil
	}
	q := u.Query()
	if code := strings.TrimSpace(q.Get("code")); code != "" && trimmedPath == "join" {
		return JoinTarget{
			BaseURL:      baseURL,
			InviteCode:   code,
			DefaultAlias: defaultAlias,
		}, nil
	}
	token := strings.TrimSpace(q.Get("key"))
	if token == "" {
		token = strings.TrimSpace(q.Get("token"))
	}
	if token == "" && u.Fragment != "" {
		if frag, ferr := url.ParseQuery(u.Fragment); ferr == nil {
			token = strings.TrimSpace(frag.Get("join"))
			if token == "" {
				token = strings.TrimSpace(frag.Get("key"))
			}
		}
	}
	if token == "" || !config.Valid(token) {
		return JoinTarget{}, errors.New("link is missing a valid invite code (/join/<CODE>) or token (?key=)")
	}
	return JoinTarget{
		BaseURL:      baseURL,
		Token:        token,
		DefaultAlias: defaultAlias,
	}, nil
}

// ParseJoinLink extracts base URL, token, and default alias from a legacy srv join/invite link.
func ParseJoinLink(raw string) (baseURL, token, defaultAlias string, err error) {
	t, err := ParseJoinTarget(raw)
	if err != nil {
		return "", "", "", err
	}
	if t.Token == "" {
		return "", "", "", errors.New("link is missing a valid token (?key= or #join=)")
	}
	return t.BaseURL, t.Token, t.DefaultAlias, nil
}

// DeriveAlias converts a hostname or IP into a valid server alias.
func DeriveAlias(host string) string {
	host = strings.TrimSpace(host)
	if host == "" {
		return "node"
	}
	candidate := host
	if net.ParseIP(host) == nil {
		if first, _, ok := strings.Cut(host, "."); ok && first != "" {
			candidate = first
		}
	}
	var b strings.Builder
	for _, r := range candidate {
		if (r >= 'A' && r <= 'Z') || (r >= 'a' && r <= 'z') || (r >= '0' && r <= '9') || r == '_' || r == '.' || r == '-' {
			b.WriteRune(r)
		} else {
			b.WriteByte('-')
		}
	}
	alias := strings.TrimLeft(b.String(), "_.-")
	if len(alias) > 100 {
		alias = alias[:100]
	}
	if !config.Alias.MatchString(alias) {
		return "node"
	}
	return alias
}

// Join implements `srv join <link> [--alias name]`.
func Join(args []string, configPath string, out io.Writer) error {
	var link, alias string
	for i := 0; i < len(args); i++ {
		arg := args[i]
		switch {
		case arg == "--alias" || arg == "-alias":
			if i+1 >= len(args) {
				return errors.New("flag --alias requires a value")
			}
			i++
			alias = strings.TrimSpace(args[i])
		case strings.HasPrefix(arg, "--alias="):
			alias = strings.TrimSpace(strings.TrimPrefix(arg, "--alias="))
		case strings.HasPrefix(arg, "-alias="):
			alias = strings.TrimSpace(strings.TrimPrefix(arg, "-alias="))
		case strings.HasPrefix(arg, "-"):
			return fmt.Errorf("unknown flag %q", arg)
		default:
			if link != "" {
				return errors.New("usage: srv join <link> [--alias name]")
			}
			link = arg
		}
	}
	if link == "" {
		return errors.New("usage: srv join <link> [--alias name]")
	}
	target, err := ParseJoinTarget(link)
	if err != nil {
		return err
	}
	baseURL := target.BaseURL
	token := target.Token
	if alias == "" {
		alias = target.DefaultAlias
	}
	if !config.Alias.MatchString(alias) {
		return fmt.Errorf("invalid alias %q", alias)
	}
	if configPath == "" {
		configPath = config.DefaultPath()
	}

	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()

	if target.InviteCode != "" && token == "" {
		devName, _ := os.Hostname()
		if devName != "" {
			devName = devName + " · " + runtime.GOOS
		} else {
			devName = "SRV CLI · " + runtime.GOOS
		}
		claimed, cerr := ClaimInvite(ctx, baseURL, target.InviteCode, devName)
		if cerr != nil {
			return fmt.Errorf("claim invite on %s: %w", baseURL, cerr)
		}
		if claimed.Token == "" {
			return errors.New("server returned empty device token")
		}
		token = claimed.Token
	}

	client := For(config.Server{Host: alias, URL: baseURL, Token: token})
	cat, err := client.Catalog(ctx)
	if err != nil {
		return fmt.Errorf("connection check for %s: %w", baseURL, err)
	}
	if err := config.UpsertNode(configPath, config.Server{
		Host:  alias,
		URL:   baseURL,
		Token: token,
	}); err != nil {
		return err
	}
	role := cat.Role
	if role == "" {
		if cat.IsAdmin || cat.CanInvite {
			role = "owner"
		} else {
			role = "team"
		}
	}
	if out != nil {
		fmt.Fprintf(out, "Connected: %s (%s, role: %s)\n", alias, baseURL, role)
	}
	return nil
}
