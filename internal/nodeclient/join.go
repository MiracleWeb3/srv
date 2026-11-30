package nodeclient

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"net/url"
	"strings"
	"time"

	"srv.local/launcher/internal/config"
)

// ParseJoinLink extracts base URL, token, and default alias from an srv join/invite link.
func ParseJoinLink(raw string) (baseURL, token, defaultAlias string, err error) {
	raw = strings.TrimSpace(raw)
	raw = strings.Trim(raw, `"'`)
	u, err := url.Parse(raw)
	if err != nil || u.Host == "" || (u.Scheme != "https" && u.Scheme != "http") {
		return "", "", "", errors.New("ожидается ссылка вида https://host/?key=<token> или https://host/#join=<token>")
	}
	q := u.Query()
	token = strings.TrimSpace(q.Get("key"))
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
		return "", "", "", errors.New("в ссылке отсутствует корректный токен (?key= или #join=)")
	}
	baseURL = u.Scheme + "://" + u.Host
	defaultAlias = DeriveAlias(u.Hostname())
	return baseURL, token, defaultAlias, nil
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
				return errors.New("флагу --alias требуется значение")
			}
			i++
			alias = strings.TrimSpace(args[i])
		case strings.HasPrefix(arg, "--alias="):
			alias = strings.TrimSpace(strings.TrimPrefix(arg, "--alias="))
		case strings.HasPrefix(arg, "-alias="):
			alias = strings.TrimSpace(strings.TrimPrefix(arg, "-alias="))
		case strings.HasPrefix(arg, "-"):
			return fmt.Errorf("неизвестный флаг %q", arg)
		default:
			if link != "" {
				return errors.New("использование: srv join <link> [--alias name]")
			}
			link = arg
		}
	}
	if link == "" {
		return errors.New("использование: srv join <link> [--alias name]")
	}
	baseURL, token, defaultAlias, err := ParseJoinLink(link)
	if err != nil {
		return err
	}
	if alias == "" {
		alias = defaultAlias
	}
	if !config.Alias.MatchString(alias) {
		return fmt.Errorf("некорректный алиас %q", alias)
	}
	if configPath == "" {
		configPath = config.DefaultPath()
	}

	client := For(config.Server{Host: alias, URL: baseURL, Token: token})
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	cat, err := client.Catalog(ctx)
	if err != nil {
		return fmt.Errorf("проверка подключения к %s: %w", baseURL, err)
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
		fmt.Fprintf(out, "Подключено: %s (%s, роль: %s)\n", alias, baseURL, role)
	}
	return nil
}
