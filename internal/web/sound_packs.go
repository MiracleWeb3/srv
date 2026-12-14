//go:build !windows

package web

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"
)

const (
	openPeonRegistryURL = "https://peonping.github.io/registry/index.json"
	registryCacheTTL    = 24 * time.Hour
	maxClipsPerPack     = 64
	maxClipBytes        = 8 * 1024 * 1024
)

type soundPackEntry struct {
	Name           string   `json:"name"`
	DisplayName    string   `json:"display_name"`
	Description    string   `json:"description,omitempty"`
	Language       string   `json:"language,omitempty"`
	SoundCount     int      `json:"sound_count,omitempty"`
	TotalSizeBytes int64    `json:"total_size_bytes,omitempty"`
	SourceRepo     string   `json:"source_repo,omitempty"`
	SourceRef      string   `json:"source_ref,omitempty"`
	SourcePath     string   `json:"source_path,omitempty"`
	ManifestSHA256 string   `json:"manifest_sha256,omitempty"`
	Tags           []string `json:"tags,omitempty"`
	IsCustom       bool     `json:"is_custom,omitempty"`
	Featured       bool     `json:"featured,omitempty"`
	Installed      bool     `json:"installed"`
}

type cespManifest struct {
	CESPVersion string                  `json:"cesp_version,omitempty"`
	Name        string                  `json:"name"`
	DisplayName string                  `json:"display_name,omitempty"`
	Language    string                  `json:"language,omitempty"`
	Categories  map[string]cespCategory `json:"categories"`
}

type cespCategory struct {
	Sounds []cespSound `json:"sounds"`
}

type cespSound struct {
	File   string `json:"file"`
	Label  string `json:"label,omitempty"`
	SHA256 string `json:"sha256,omitempty"`
}

var (
	soundPackInstallMu sync.Mutex
	soundPackHTTP      = &http.Client{Timeout: 20 * time.Second}
)

func soundPacksRootDir() string {
	if custom := strings.TrimSpace(os.Getenv("SRV_SOUND_PACKS_DIR")); custom != "" {
		return custom
	}
	if cfgDir, err := os.UserConfigDir(); err == nil && cfgDir != "" {
		return filepath.Join(cfgDir, "srv", "sound-packs")
	}
	if home, err := os.UserHomeDir(); err == nil && home != "" {
		return filepath.Join(home, ".config", "srv", "sound-packs")
	}
	return filepath.Join(os.TempDir(), "srv-sound-packs")
}

func isSafeSoundPackID(id string) bool {
	if id == "" || len(id) > 80 || strings.HasPrefix(id, ".") || strings.Contains(id, "..") {
		return false
	}
	for i := 0; i < len(id); i++ {
		c := id[i]
		ok := (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_' || c == '-' || c == '.'
		if !ok {
			return false
		}
	}
	return true
}

func allowedAudioContentType(ext string) (string, bool) {
	switch strings.ToLower(strings.TrimPrefix(ext, ".")) {
	case "wav":
		return "audio/wav", true
	case "mp3":
		return "audio/mpeg", true
	case "ogg":
		return "audio/ogg", true
	case "flac":
		return "audio/flac", true
	case "m4a":
		return "audio/mp4", true
	default:
		return "", false
	}
}

func resolveSafePackClipPath(packDir, rel string) (string, string, error) {
	trimmed := strings.TrimSpace(rel)
	trimmed = strings.TrimPrefix(trimmed, "./")
	if trimmed == "" || strings.Contains(trimmed, "\\") || strings.HasPrefix(trimmed, "/") {
		return "", "", fmt.Errorf("invalid clip path: %q", rel)
	}
	cleaned := filepath.Clean(trimmed)
	if cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, ".."+string(filepath.Separator)) || filepath.IsAbs(cleaned) {
		return "", "", fmt.Errorf("unsafe clip path: %q", rel)
	}
	ctype, ok := allowedAudioContentType(filepath.Ext(cleaned))
	if !ok {
		return "", "", fmt.Errorf("unsupported audio extension: %q", rel)
	}
	full := filepath.Join(packDir, cleaned)
	relCheck, err := filepath.Rel(packDir, full)
	if err != nil || strings.HasPrefix(relCheck, "..") {
		return "", "", fmt.Errorf("clip escapes pack dir: %q", rel)
	}
	return full, ctype, nil
}

func featuredSoundPacks() []soundPackEntry {
	return []soundPackEntry{
		{Name: "peon_ru", DisplayName: "Орк-рабочий (Warcraft III · RU)", Description: "«Готов вкалывать!», «Чё надо, хозяин?»", Language: "ru", SoundCount: 25, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.3.0", SourcePath: "peon_ru", Tags: []string{"warcraft", "wc3", "peon", "ru"}, Featured: true},
		{Name: "peasant_ru", DisplayName: "Крестьянин (Warcraft III · RU)", Description: "«Опять работа!», «Дело сделано!»", Language: "ru", SoundCount: 18, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.0.0", SourcePath: "peasant_ru", Tags: []string{"warcraft", "wc3", "peasant", "ru"}, Featured: true},
		{Name: "acolyte_ru", DisplayName: "Послушник (Warcraft III · RU)", Description: "«Жизнь за Нер'зула!»", Language: "ru", SoundCount: 30, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.0.0", SourcePath: "acolyte_ru", Tags: []string{"warcraft", "wc3", "acolyte", "ru"}, Featured: true},
		{Name: "arthas_ru", DisplayName: "Артас (Warcraft III · RU)", Description: "Рыцарь Смерти — русская озвучка", Language: "ru", SoundCount: 20, SourceRepo: "samokay/arthas_ru", SourceRef: "v1.0.0", SourcePath: ".", Tags: []string{"warcraft", "wc3", "arthas", "ru"}, Featured: true},
		{Name: "brewmaster_ru", DisplayName: "Пандарен (Warcraft III · RU)", Description: "Пивовар — фразы и тосты на русском", Language: "ru", SoundCount: 23, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.0.0", SourcePath: "brewmaster_ru", Tags: []string{"warcraft", "wc3", "pandaren", "ru"}, Featured: true},
		{Name: "peon", DisplayName: "Orc Peon (Warcraft III · EN)", Description: "\"Work, work!\", \"Job's done!\"", Language: "en", SoundCount: 27, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.0.0", SourcePath: "peon", Tags: []string{"warcraft", "wc3", "peon", "en"}, Featured: true},
		{Name: "peasant", DisplayName: "Human Peasant (Warcraft III · EN)", Description: "\"Ready to work!\", \"Job's done!\"", Language: "en", SoundCount: 25, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.0.0", SourcePath: "peasant", Tags: []string{"warcraft", "wc3", "peasant", "en"}, Featured: true},
		{Name: "glados", DisplayName: "GLaDOS (Portal)", Description: "Aperture Science deadpan voice lines", Language: "en", SoundCount: 23, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.0.0", SourcePath: "glados", Tags: []string{"portal", "valve", "glados"}, Featured: true},
		{Name: "hl2", DisplayName: "Half-Life 2 (HEV Suit)", Description: "Black Mesa HEV telemetry & alerts", Language: "en", SoundCount: 15, SourceRepo: "nikolai-momot/peonping-hl2", SourceRef: "v1.0.0", SourcePath: ".", Tags: []string{"half-life", "hl2", "hev", "valve"}, Featured: true},
		{Name: "dota2_invoker", DisplayName: "Invoker (Dota 2)", Description: "Arcane voice lines & mastery", Language: "en", SoundCount: 24, SourceRepo: "bwarren2/peonpack-invoker", SourceRef: "v1.0.0", SourcePath: ".", Tags: []string{"dota", "dota2", "invoker"}, Featured: true},
		{Name: "dota2_axe", DisplayName: "Axe (Dota 2)", Description: "\"Axe says good day, sir!\"", Language: "en", SoundCount: 20, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.3.0", SourcePath: "dota2_axe", Tags: []string{"dota", "dota2", "axe"}, Featured: true},
		{Name: "dota2_zeus", DisplayName: "Zeus (Dota 2)", Description: "Thunder God voice lines & calls", Language: "en", SoundCount: 34, SourceRepo: "kmelkon/openpeon-dota2", SourceRef: "main", SourcePath: "dota2_zeus", Tags: []string{"dota", "dota2", "zeus"}, Featured: true},
		{Name: "aoe2", DisplayName: "Age of Empires II", Description: "\"Wololo!\" & 42 classic RTS taunts", Language: "en", SoundCount: 42, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.0.0", SourcePath: "aoe2", Tags: []string{"aoe2", "wololo", "rts"}, Featured: true},
		{Name: "counterstrike", DisplayName: "Counter-Strike", Description: "Classic tactical radio calls", Language: "en", SoundCount: 15, SourceRepo: "colbyfayock/openpeon-counterstrike", SourceRef: "v1.0.2", SourcePath: ".", Tags: []string{"cs", "counter-strike", "fps"}, Featured: true},
		{Name: "gta-san-andreas", DisplayName: "GTA San Andreas", Description: "Mission Passed & Grove Street cues", Language: "en", SoundCount: 9, SourceRepo: "cybersnus/gta-sa-peonping", SourceRef: "v1.1.0", SourcePath: ".", Tags: []string{"gta", "rockstar", "meme"}, Featured: true},
		{Name: "hd2_helldiver", DisplayName: "Helldivers 2", Description: "Super Earth squad comms", Language: "en", SoundCount: 31, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.0.0", SourcePath: "hd2_helldiver", Tags: []string{"helldivers", "squad"}, Featured: true},
		{Name: "sc_scv", DisplayName: "StarCraft SCV", Description: "\"SCV good to go, sir!\"", Language: "en", SoundCount: 19, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.2.0", SourcePath: "sc_scv", Tags: []string{"starcraft", "scv", "rts"}, Featured: true},
		{Name: "ds1-solaire", DisplayName: "Solaire (Dark Souls)", Description: "\"Praise the Sun!\"", Language: "en", SoundCount: 41, SourceRepo: "jmfiebak/openpeon-solaire-sound-pack", SourceRef: "v1.0.3", SourcePath: ".", Tags: []string{"dark-souls", "solaire"}, Featured: true},
		{Name: "duke_nukem", DisplayName: "Duke Nukem", Description: "Classic action hero one-liners", Language: "en", SoundCount: 24, SourceRepo: "PeonPing/og-packs", SourceRef: "v1.0.0", SourcePath: "duke_nukem", Tags: []string{"duke", "fps"}, Featured: true},
		{Name: "hal_2001", DisplayName: "HAL 9000 (2001)", Description: "\"I'm sorry, Dave\"", Language: "en", SoundCount: 17, SourceRepo: "jquintus/openpeon-hal-2001", SourceRef: "v1.0.0", SourcePath: ".", Tags: []string{"hal", "movie", "ai"}, Featured: true},
		{Name: "mr_meeseeks", DisplayName: "Mr. Meeseeks (Rick & Morty)", Description: "\"I'm Mr. Meeseeks, look at me!\"", Language: "en", SoundCount: 30, SourceRepo: "kasperhendriks/openpeon-mrmeeseeks", SourceRef: "v1.0.0", SourcePath: ".", Tags: []string{"rick", "morty", "tv"}, Featured: true},
	}
}

func (p soundPackEntry) rawBaseURL() string {
	repo := strings.Trim(strings.TrimSpace(p.SourceRepo), "/")
	ref := strings.Trim(strings.TrimSpace(p.SourceRef), "/")
	if repo == "" || ref == "" {
		return ""
	}
	sub := strings.Trim(strings.TrimSpace(p.SourcePath), "/")
	if sub == "" || sub == "." {
		return fmt.Sprintf("https://raw.githubusercontent.com/%s/%s", repo, ref)
	}
	return fmt.Sprintf("https://raw.githubusercontent.com/%s/%s/%s", repo, ref, sub)
}

func loadManifestFromDir(root, packID string) (*cespManifest, error) {
	if !isSafeSoundPackID(packID) {
		return nil, errors.New("invalid pack id")
	}
	dir := filepath.Join(root, packID)
	info, err := os.Stat(dir)
	if err != nil || !info.IsDir() {
		return nil, os.ErrNotExist
	}
	manifestFile := filepath.Join(dir, "openpeon.json")
	if raw, err := os.ReadFile(manifestFile); err == nil {
		var m cespManifest
		if err := json.Unmarshal(raw, &m); err != nil {
			return nil, err
		}
		if m.Name == "" {
			m.Name = packID
		}
		return &m, nil
	}
	return buildSyntheticFolderManifest(dir, packID)
}

func buildSyntheticFolderManifest(dir, packID string) (*cespManifest, error) {
	var files []string
	seen := map[string]bool{}
	for _, sub := range []string{dir, filepath.Join(dir, "sounds")} {
		entries, err := os.ReadDir(sub)
		if err != nil {
			continue
		}
		for _, e := range entries {
			if e.IsDir() {
				continue
			}
			full := filepath.Join(sub, e.Name())
			if _, ok := allowedAudioContentType(filepath.Ext(full)); !ok {
				continue
			}
			rel, err := filepath.Rel(dir, full)
			if err != nil {
				continue
			}
			rel = filepath.ToSlash(rel)
			if !seen[rel] {
				seen[rel] = true
				files = append(files, rel)
			}
		}
	}
	if len(files) == 0 {
		return nil, os.ErrNotExist
	}
	sort.Strings(files)
	cats := map[string]cespCategory{}
	for _, rel := range files {
		base := strings.TrimSuffix(filepath.Base(rel), filepath.Ext(rel))
		low := strings.ToLower(base)
		cat := "task.complete"
		switch {
		case strings.Contains(low, "err") || strings.Contains(low, "fail") || strings.Contains(low, "died") || strings.Contains(low, "dead") || strings.Contains(low, "alarm"):
			cat = "task.error"
		case strings.Contains(low, "what") || strings.Contains(low, "ask") || strings.Contains(low, "quest") || strings.Contains(low, "wait") || strings.Contains(low, "input"):
			cat = "input.required"
		case strings.Contains(low, "ready") || strings.Contains(low, "start"):
			cat = "session.start"
		}
		c := cats[cat]
		c.Sounds = append(c.Sounds, cespSound{
			File:  rel,
			Label: strings.NewReplacer("_", " ", "-", " ").Replace(base),
		})
		cats[cat] = c
	}
	return &cespManifest{
		CESPVersion: "1.0",
		Name:        packID,
		DisplayName: strings.NewReplacer("_", " ", "-", " ").Replace(packID),
		Categories:  cats,
	}, nil
}

func packHasClipsOnDisk(root, packID string) bool {
	m, err := loadManifestFromDir(root, packID)
	if err != nil {
		return false
	}
	dir := filepath.Join(root, packID)
	for _, cat := range m.Categories {
		for _, s := range cat.Sounds {
			if full, _, err := resolveSafePackClipPath(dir, s.File); err == nil {
				if st, err := os.Stat(full); err == nil && !st.IsDir() {
					return true
				}
			}
		}
	}
	return false
}

func loadSoundPackCatalog(root string, forceRefresh bool) []soundPackEntry {
	regPath := filepath.Join(root, "registry.json")
	needFetch := forceRefresh
	if !needFetch {
		if st, err := os.Stat(regPath); err != nil || time.Since(st.ModTime()) > registryCacheTTL {
			needFetch = true
		}
	}
	if needFetch {
		if resp, err := soundPackHTTP.Get(openPeonRegistryURL); err == nil {
			defer resp.Body.Close()
			if resp.StatusCode == http.StatusOK {
				if body, err := io.ReadAll(io.LimitReader(resp.Body, 4*1024*1024)); err == nil && len(body) > 16 {
					_ = os.MkdirAll(root, 0o755)
					tmp := regPath + ".tmp"
					if os.WriteFile(tmp, body, 0o644) == nil {
						_ = os.Rename(tmp, regPath)
					}
				}
			}
		}
	}

	merged := featuredSoundPacks()
	byName := make(map[string]int, len(merged)+400)
	for i := range merged {
		byName[merged[i].Name] = i
	}

	if raw, err := os.ReadFile(regPath); err == nil {
		var idx struct {
			Packs []soundPackEntry `json:"packs"`
		}
		if json.Unmarshal(raw, &idx) == nil {
			for _, p := range idx.Packs {
				if !isSafeSoundPackID(p.Name) {
					continue
				}
				if pos, ok := byName[p.Name]; ok {
					cur := &merged[pos]
					if p.SourceRepo != "" {
						cur.SourceRepo = p.SourceRepo
					}
					if p.SourceRef != "" {
						cur.SourceRef = p.SourceRef
					}
					if p.SourcePath != "" {
						cur.SourcePath = p.SourcePath
					}
					if p.ManifestSHA256 != "" {
						cur.ManifestSHA256 = p.ManifestSHA256
					}
					if p.SoundCount > 0 {
						cur.SoundCount = p.SoundCount
					}
				} else {
					byName[p.Name] = len(merged)
					merged = append(merged, p)
				}
			}
		}
	}

	// Discover custom local folders inside sound-packs/
	if entries, err := os.ReadDir(root); err == nil {
		for _, e := range entries {
			if !e.IsDir() || !isSafeSoundPackID(e.Name()) {
				continue
			}
			if _, exists := byName[e.Name()]; exists {
				continue
			}
			if m, err := loadManifestFromDir(root, e.Name()); err == nil {
				count := 0
				for _, c := range m.Categories {
					count += len(c.Sounds)
				}
				if count == 0 {
					continue
				}
				title := m.DisplayName
				if strings.TrimSpace(title) == "" {
					title = e.Name()
				}
				byName[e.Name()] = len(merged)
				merged = append([]soundPackEntry{{
					Name:        e.Name(),
					DisplayName: title,
					Description: fmt.Sprintf("Local pack · %d clips", count),
					Language:    m.Language,
					SoundCount:  count,
					IsCustom:    true,
					Installed:   true,
				}}, merged...)
			}
		}
	}

	for i := range merged {
		if !merged[i].Installed {
			merged[i].Installed = packHasClipsOnDisk(root, merged[i].Name)
		}
	}
	return merged
}

func looksLikeAudioPayload(b []byte) bool {
	if len(b) < 12 {
		return false
	}
	if string(b[:4]) == "RIFF" && string(b[8:12]) == "WAVE" {
		return true
	}
	if string(b[:3]) == "ID3" || string(b[:4]) == "OggS" || string(b[:4]) == "fLaC" ||
		(b[0] == 0xFF && (b[1]&0xE0) == 0xE0) || string(b[4:8]) == "ftyp" {
		return true
	}
	trimmed := strings.TrimSpace(string(b[:min(len(b), 64)]))
	return !strings.HasPrefix(trimmed, "<") && !strings.HasPrefix(trimmed, "{")
}

func installSoundPackToDisk(root string, pack soundPackEntry) (*cespManifest, error) {
	if !isSafeSoundPackID(pack.Name) {
		return nil, errors.New("invalid pack id")
	}
	baseURL := pack.rawBaseURL()
	if baseURL == "" {
		return nil, errors.New("pack has no remote source")
	}

	soundPackInstallMu.Lock()
	defer soundPackInstallMu.Unlock()

	candidateBases := []string{baseURL}
	repo := strings.Trim(strings.TrimSpace(pack.SourceRepo), "/")
	sub := strings.Trim(strings.TrimSpace(pack.SourcePath), "/")
	if repo != "" && strings.TrimSpace(pack.SourceRef) != "main" {
		mainBase := fmt.Sprintf("https://raw.githubusercontent.com/%s/main", repo)
		if sub != "" && sub != "." {
			mainBase += "/" + sub
		}
		candidateBases = append(candidateBases, mainBase)
	}

	var resolvedBase string
	var manifestBytes []byte
	var lastErr error
	for _, base := range candidateBases {
		for _, fname := range []string{"openpeon.json", "manifest.json"} {
			resp, err := soundPackHTTP.Get(base + "/" + fname)
			if err != nil {
				lastErr = err
				continue
			}
			body, rerr := io.ReadAll(io.LimitReader(resp.Body, 512*1024))
			resp.Body.Close()
			if rerr == nil && resp.StatusCode == http.StatusOK && len(body) > 0 {
				resolvedBase = base
				manifestBytes = body
				break
			}
			lastErr = fmt.Errorf("manifest HTTP %d", resp.StatusCode)
		}
		if len(manifestBytes) > 0 {
			break
		}
	}
	if len(manifestBytes) == 0 {
		if lastErr == nil {
			lastErr = errors.New("manifest unavailable")
		}
		return nil, lastErr
	}
	var m cespManifest
	if err := json.Unmarshal(manifestBytes, &m); err != nil {
		return nil, err
	}
	targetDir := filepath.Join(root, pack.Name)
	if err := os.MkdirAll(targetDir, 0o755); err != nil {
		return nil, err
	}

	seen := map[string]bool{}
	var clips []cespSound
	for _, cat := range m.Categories {
		for _, s := range cat.Sounds {
			if len(clips) >= maxClipsPerPack {
				break
			}
			if !seen[s.File] {
				seen[s.File] = true
				clips = append(clips, s)
			}
		}
	}
	if len(clips) == 0 {
		return nil, errors.New("pack has no clips")
	}

	// Download up to 8 clips concurrently for sub-second pack installation.
	sem := make(chan struct{}, 8)
	var wg sync.WaitGroup
	var dlMu sync.Mutex
	downloaded := 0
	for _, clip := range clips {
		clip := clip
		dest, _, err := resolveSafePackClipPath(targetDir, clip.File)
		if err != nil {
			continue
		}
		if existing, err := os.ReadFile(dest); err == nil && looksLikeAudioPayload(existing) {
			if clip.SHA256 == "" {
				dlMu.Lock()
				downloaded++
				dlMu.Unlock()
				continue
			}
			sum := sha256.Sum256(existing)
			if strings.EqualFold(hex.EncodeToString(sum[:]), strings.TrimSpace(clip.SHA256)) {
				dlMu.Lock()
				downloaded++
				dlMu.Unlock()
				continue
			}
		}
		wg.Add(1)
		sem <- struct{}{}
		go func() {
			defer wg.Done()
			defer func() { <-sem }()
			segs := strings.Split(filepath.ToSlash(clip.File), "/")
			for i, seg := range segs {
				segs[i] = url.PathEscape(seg)
			}
			clipResp, err := soundPackHTTP.Get(resolvedBase + "/" + strings.Join(segs, "/"))
			if err != nil {
				return
			}
			clipBytes, readErr := io.ReadAll(io.LimitReader(clipResp.Body, maxClipBytes+1))
			clipResp.Body.Close()
			if readErr != nil || clipResp.StatusCode != http.StatusOK || len(clipBytes) == 0 || len(clipBytes) > maxClipBytes || !looksLikeAudioPayload(clipBytes) {
				return
			}
			_ = os.MkdirAll(filepath.Dir(dest), 0o755)
			tmp := dest + ".part"
			if os.WriteFile(tmp, clipBytes, 0o644) == nil && os.Rename(tmp, dest) == nil {
				dlMu.Lock()
				downloaded++
				dlMu.Unlock()
			} else {
				_ = os.Remove(tmp)
			}
		}()
	}
	wg.Wait()
	if downloaded == 0 {
		return nil, errors.New("failed to download pack audio clips")
	}
	tmpManifest := filepath.Join(targetDir, "openpeon.json.tmp")
	if err := os.WriteFile(tmpManifest, manifestBytes, 0o644); err != nil {
		return nil, err
	}
	if err := os.Rename(tmpManifest, filepath.Join(targetDir, "openpeon.json")); err != nil {
		return nil, err
	}
	if m.Name == "" {
		m.Name = pack.Name
	}
	return &m, nil
}

func isSoundPacksRoute(r *http.Request, parts []string) bool {
	if len(parts) < 2 || parts[0] != "sound-packs" {
		return false
	}
	switch parts[1] {
	case "catalog":
		return len(parts) == 2 && r.Method == http.MethodGet
	case "install":
		return len(parts) == 2 && r.Method == http.MethodPost
	case "pack":
		return len(parts) == 3 && r.Method == http.MethodGet && isSafeSoundPackID(parts[2])
	case "audio":
		return len(parts) >= 4 && r.Method == http.MethodGet && isSafeSoundPackID(parts[2])
	default:
		return false
	}
}

func (s *server) handleSoundPacks(w http.ResponseWriter, r *http.Request, parts []string) {
	root := soundPacksRootDir()
	switch parts[1] {
	case "catalog":
		force := r.URL.Query().Get("refresh") == "1"
		packs := loadSoundPackCatalog(root, force)
		jsonOut(w, map[string]any{
			"total": len(packs),
			"packs": packs,
		})
	case "install":
		var req struct {
			Name string `json:"name"`
		}
		if !decode(w, r, &req) {
			return
		}
		packID := strings.TrimSpace(req.Name)
		if !isSafeSoundPackID(packID) {
			http.Error(w, "Invalid sound pack name", http.StatusBadRequest)
			return
		}
		if packHasClipsOnDisk(root, packID) {
			if m, err := loadManifestFromDir(root, packID); err == nil {
				jsonOut(w, m)
				return
			}
		}
		catalog := loadSoundPackCatalog(root, false)
		var found *soundPackEntry
		for i := range catalog {
			if catalog[i].Name == packID {
				found = &catalog[i]
				break
			}
		}
		if found == nil {
			http.Error(w, "Sound pack not found in catalog", http.StatusNotFound)
			return
		}
		m, err := installSoundPackToDisk(root, *found)
		if err != nil {
			http.Error(w, "Install failed: "+err.Error(), http.StatusBadGateway)
			return
		}
		jsonOut(w, m)
	case "pack":
		packID := parts[2]
		if m, err := loadManifestFromDir(root, packID); err == nil && packHasClipsOnDisk(root, packID) {
			jsonOut(w, m)
			return
		}
		catalog := loadSoundPackCatalog(root, false)
		for i := range catalog {
			if catalog[i].Name == packID {
				m, err := installSoundPackToDisk(root, catalog[i])
				if err != nil {
					http.Error(w, "Install failed: "+err.Error(), http.StatusBadGateway)
					return
				}
				jsonOut(w, m)
				return
			}
		}
		missing(w)
	case "audio":
		packID := parts[2]
		rel := strings.Join(parts[3:], "/")
		if decoded, err := url.PathUnescape(rel); err == nil {
			rel = decoded
		}
		packDir := filepath.Join(root, packID)
		full, ctype, err := resolveSafePackClipPath(packDir, rel)
		if err != nil {
			missing(w)
			return
		}
		data, err := os.ReadFile(full)
		if err != nil {
			missing(w)
			return
		}
		w.Header().Set("Content-Type", ctype)
		w.Header().Set("Cache-Control", "private, max-age=86400")
		_, _ = w.Write(data)
	default:
		missing(w)
	}
}
