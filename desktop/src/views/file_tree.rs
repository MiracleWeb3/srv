use gpui::{rgb, Rgba};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::client::{FileEntry, FileListing};
use crate::icons;
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
struct VisibleCacheKey {
    revision: u64,
    children_len: usize,
    expanded_len: usize,
    loading_len: usize,
    root_len: usize,
}

type VisibleRowsCache = Option<(VisibleCacheKey, Arc<[VisibleTreeRow]>)>;

/// VS Code-style nested Explorer tree state with cached lazy-loaded subdirectories.
#[derive(Default)]
pub struct FileTreeState {
    pub server_host: String,
    pub root_path: String,
    pub parent_path: String,
    pub children: HashMap<String, Vec<FileEntry>>,
    pub expanded: HashSet<String>,
    pub loading: HashSet<String>,
    pub selected: Option<String>,
    pub show_hidden: bool,
    pub error: Option<String>,
    pub anim_seq: u64,
    revision: u64,
    cached_visible: RefCell<VisibleRowsCache>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleTreeRow {
    pub path: String,
    pub parent_dir: String,
    pub name: String,
    pub is_dir: bool,
    pub size: i64,
    pub depth: usize,
    pub is_expanded: bool,
    pub is_loading: bool,
    pub is_empty_placeholder: bool,
}

pub fn format_size(bytes: i64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn join_remote_path(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn sort_vscode_entries(entries: &mut [FileEntry]) {
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
}

impl FileTreeState {
    #[inline]
    pub fn invalidate_cache(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        *self.cached_visible.get_mut() = None;
    }

    #[inline]
    fn cache_key(&self) -> VisibleCacheKey {
        VisibleCacheKey {
            revision: self.revision,
            children_len: self.children.len(),
            expanded_len: self.expanded.len(),
            loading_len: self.loading.len(),
            root_len: self.root_path.len(),
        }
    }

    pub fn reset_for_server(&mut self, host: &str) {
        if self.server_host != host {
            self.server_host = host.to_string();
            self.root_path.clear();
            self.parent_path.clear();
            self.children.clear();
            self.expanded.clear();
            self.loading.clear();
            self.selected = None;
            self.error = None;
            self.anim_seq = self.anim_seq.wrapping_add(1);
            self.invalidate_cache();
        }
    }

    pub fn root_display_name(&self) -> String {
        if self.root_path.is_empty() || self.root_path == "~" {
            return "HOME".into();
        }
        if self.root_path == "/" {
            return "/".into();
        }
        self.root_path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("FILES")
            .to_ascii_uppercase()
    }

    pub fn is_root_loading(&self) -> bool {
        !self.root_path.is_empty() && self.loading.contains(&self.root_path)
            || (self.root_path.is_empty() && !self.loading.is_empty())
    }

    pub fn apply_root_listing(&mut self, host: &str, listing: FileListing) {
        self.apply_root_listing_if_changed(host, listing);
    }

    /// Applies a root directory listing and returns `true` only if visible tree state
    /// actually changed (enabling zero-repaint background Explorer sync).
    pub fn apply_root_listing_if_changed(&mut self, host: &str, mut listing: FileListing) -> bool {
        let root_changed = self.server_host != host || self.root_path != listing.path;
        let cleared_loading =
            self.loading.remove(&listing.path) | self.loading.remove("~");
        sort_vscode_entries(&mut listing.entries);
        let unchanged = !root_changed
            && !cleared_loading
            && self.parent_path == listing.parent
            && self.error.is_none()
            && self.children.get(&listing.path) == Some(&listing.entries);
        if unchanged {
            return false;
        }
        self.server_host = host.to_string();
        self.root_path = listing.path.clone();
        self.parent_path = listing.parent.clone();
        self.error = None;

        if root_changed {
            self.children.clear();
            self.expanded.clear();
            self.selected = None;
            self.anim_seq = self.anim_seq.wrapping_add(1);
        }
        let path_key = listing.path.clone();
        self.children.insert(listing.path, listing.entries);
        if !root_changed {
            self.prune_missing_expanded_for_parent(&path_key);
        }
        self.invalidate_cache();
        true
    }

    pub fn apply_child_listing(&mut self, listing: FileListing) {
        self.apply_child_listing_if_changed(listing);
    }

    /// Applies a subdirectory listing and returns `true` only if state changed.
    pub fn apply_child_listing_if_changed(&mut self, mut listing: FileListing) -> bool {
        let cleared_loading = self.loading.remove(&listing.path);
        sort_vscode_entries(&mut listing.entries);
        let unchanged = !cleared_loading
            && self.error.is_none()
            && self.children.get(&listing.path) == Some(&listing.entries);
        if unchanged {
            return false;
        }
        self.error = None;
        let path_key = listing.path.clone();
        self.children.insert(listing.path, listing.entries);
        self.prune_missing_expanded_for_parent(&path_key);
        self.invalidate_cache();
        true
    }

    fn prune_missing_expanded_for_parent(&mut self, parent: &str) {
        let Some(entries) = self.children.get(parent) else {
            return;
        };
        let valid_dirs: HashSet<String> = entries
            .iter()
            .filter(|e| e.is_dir)
            .map(|e| join_remote_path(parent, &e.name))
            .collect();
        let stale: Vec<String> = self
            .expanded
            .iter()
            .filter(|dir| {
                let direct_parent = dir
                    .rsplit_once('/')
                    .map(|(p, _)| if p.is_empty() { "/" } else { p })
                    .unwrap_or("");
                direct_parent == parent && !valid_dirs.contains(*dir)
            })
            .cloned()
            .collect();
        for dir in stale {
            let prefix = format!("{dir}/");
            self.expanded.retain(|p| p != &dir && !p.starts_with(&prefix));
            self.children.retain(|p, _| p != &dir && !p.starts_with(&prefix));
            if self
                .selected
                .as_deref()
                .is_some_and(|s| s == dir || s.starts_with(&prefix))
            {
                self.selected = None;
            }
        }
    }

    /// Toggles a directory's expanded state. Returns `true` if children should be fetched.
    pub fn toggle_dir(&mut self, dir_path: &str) -> bool {
        self.selected = Some(dir_path.to_string());
        if self.expanded.remove(dir_path) {
            self.invalidate_cache();
            return false;
        }
        self.expanded.insert(dir_path.to_string());
        let needs_fetch = if !self.children.contains_key(dir_path) {
            self.loading.insert(dir_path.to_string());
            true
        } else {
            false
        };
        self.invalidate_cache();
        needs_fetch
    }

    pub fn collapse_all(&mut self) {
        if !self.expanded.is_empty() {
            self.expanded.clear();
            self.invalidate_cache();
        }
    }

    /// Returns the target directory for New File / New Folder operations:
    /// - if the selected item is a directory in `self.children`, returns that directory path;
    /// - if the selected item is a file, returns its parent directory;
    /// - otherwise returns `fallback`.
    pub fn selected_target_dir(&self, fallback: &str) -> String {
        let Some(sel) = self.selected.as_deref().filter(|s| !s.is_empty()) else {
            return fallback.to_string();
        };
        if self.children.contains_key(sel) {
            return sel.to_string();
        }
        let parent = sel
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p });
        if let Some(p) = parent {
            if let Some(entries) = self.children.get(p) {
                if let Some(entry) = entries.iter().find(|e| join_remote_path(p, &e.name) == sel) {
                    return if entry.is_dir {
                        sel.to_string()
                    } else {
                        p.to_string()
                    };
                }
            }
            return p.to_string();
        }
        fallback.to_string()
    }

    pub fn visible_rows_arc(&self) -> Arc<[VisibleTreeRow]> {
        let key = self.cache_key();
        if let Some((cached_key, ref arc)) = *self.cached_visible.borrow() {
            if cached_key == key {
                return arc.clone();
            }
        }
        let mut out = Vec::new();
        if !self.root_path.is_empty() {
            self.collect_rows(&self.root_path, 0, &mut out);
        }
        let arc: Arc<[VisibleTreeRow]> = Arc::from(out);
        *self.cached_visible.borrow_mut() = Some((key, arc.clone()));
        arc
    }

    pub fn visible_rows(&self) -> Vec<VisibleTreeRow> {
        self.visible_rows_arc().to_vec()
    }

    fn collect_rows(&self, dir: &str, depth: usize, out: &mut Vec<VisibleTreeRow>) {
        // Hard depth cap prevents pathological symlink cycles from freezing UI.
        if depth > 14 {
            return;
        }
        let Some(entries) = self.children.get(dir) else {
            return;
        };
        for entry in entries {
            let full = join_remote_path(dir, &entry.name);
            let is_expanded = entry.is_dir && self.expanded.contains(&full);
            let is_loading = entry.is_dir && self.loading.contains(&full);
            out.push(VisibleTreeRow {
                path: full.clone(),
                parent_dir: dir.to_string(),
                name: entry.name.clone(),
                is_dir: entry.is_dir,
                size: entry.size,
                depth,
                is_expanded,
                is_loading,
                is_empty_placeholder: false,
            });
            if is_expanded {
                if let Some(sub) = self.children.get(&full) {
                    if sub.is_empty() {
                        out.push(VisibleTreeRow {
                            path: format!("{full}::__empty"),
                            parent_dir: full.clone(),
                            name: "(empty)".into(),
                            is_dir: false,
                            size: 0,
                            depth: depth + 1,
                            is_expanded: false,
                            is_loading: false,
                            is_empty_placeholder: true,
                        });
                    } else {
                        self.collect_rows(&full, depth + 1, out);
                    }
                }
            }
        }
    }

    /// Splits the current root path into clickable VS Code breadcrumb segments: `(label, full_path)`.
    pub fn root_crumbs(&self) -> Vec<(String, String)> {
        let p = self.root_path.trim();
        if p.is_empty() || p == "~" {
            return vec![("~".into(), "~".into())];
        }
        if p == "/" {
            return vec![("/".into(), "/".into())];
        }
        let mut crumbs = Vec::new();
        let mut acc = String::new();
        for seg in p.split('/').filter(|s| !s.is_empty()) {
            acc.push('/');
            acc.push_str(seg);
            crumbs.push((seg.to_string(), acc.clone()));
        }
        // Keep the last 4 segments so deep paths never overflow the narrow Explorer rail,
        // prepending a clickable "…" crumb targeting the parent just above the visible tail.
        if crumbs.len() > 4 {
            let drop_count = crumbs.len() - 4;
            let parent_before_visible = crumbs[drop_count - 1].1.clone();
            crumbs.drain(0..drop_count);
            crumbs.insert(0, ("…".into(), parent_before_visible));
        }
        crumbs
    }

    pub fn prune_deleted_path(&mut self, path: &str) {
        let norm = path.trim_end_matches('/');
        let prefix = if norm.is_empty() {
            "/".to_string()
        } else {
            format!("{norm}/")
        };
        let matches = |p: &str| p == norm || p.starts_with(&prefix);
        if self.selected.as_deref().is_some_and(matches) {
            self.selected = None;
        }
        self.expanded.retain(|p| !matches(p));
        self.loading.retain(|p| !matches(p));
        self.children.retain(|p, _| !matches(p));
        let parent = norm
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p })
            .unwrap_or(&self.root_path);
        if let Some(name) = norm.rsplit('/').next().filter(|s| !s.is_empty()) {
            if let Some(entries) = self.children.get_mut(parent) {
                entries.retain(|e| e.name != name);
            }
        }
        self.invalidate_cache();
    }
}

/// Returns `(codicon_svg, tint_color)` matching VS Code's colorful file-type recognition.
pub fn file_icon_and_color(name: &str, is_dir: bool, is_expanded: bool) -> (&'static str, Rgba) {
    file_icon_and_color_for_theme(name, is_dir, is_expanded, theme::current_theme())
}

fn file_icon_and_color_for_theme(
    name: &str,
    is_dir: bool,
    is_expanded: bool,
    theme_id: theme::ThemeId,
) -> (&'static str, Rgba) {
    if is_dir {
        let icon = if is_expanded {
            icons::FOLDER_OPENED
        } else {
            icons::FOLDER
        };
        return (icon, theme::folder_tint());
    }

    let warm_obsidian = theme_id == theme::ThemeId::WarmObsidian;
    let lower = name.to_ascii_lowercase();
    if lower == "dockerfile" || lower.starts_with("dockerfile.") || lower == "makefile" {
        return (
            icons::FILE_CODE,
            rgb(if warm_obsidian { 0x8CB09E } else { 0x56C288 }),
        );
    }
    if lower == "cargo.toml" || lower == "go.mod" || lower == "package.json" {
        return (icons::FILE_CODE, rgb(0xE0A84B));
    }

    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "rs" => (icons::FILE_CODE, rgb(0xE87E4D)),
        "go" => (
            icons::FILE_CODE,
            rgb(if warm_obsidian { 0x8CB09E } else { 0x4FC3F7 }),
        ),
        "ts" | "tsx" | "mts" => (
            icons::FILE_CODE,
            rgb(if warm_obsidian { 0xD4A968 } else { 0x4B9CE8 }),
        ),
        "js" | "jsx" | "mjs" | "cjs" => (icons::FILE_CODE, rgb(0xE8C958)),
        "py" | "pyi" => (icons::FILE_CODE, rgb(0x73BF69)),
        "c" | "h" | "cpp" | "cc" | "hpp" => (
            icons::FILE_CODE,
            rgb(if warm_obsidian { 0xC9986E } else { 0x6BA4E8 }),
        ),
        "sh" | "bash" | "zsh" | "fish" => (icons::FILE_CODE, rgb(0x55C48B)),
        "html" | "htm" => (icons::FILE_CODE, rgb(0xE67E45)),
        "css" | "scss" | "less" => (
            icons::FILE_CODE,
            rgb(if warm_obsidian { 0xC98D7E } else { 0xE06C9F }),
        ),
        "json" | "toml" | "yaml" | "yml" | "ini" | "conf" | "env" => {
            (icons::FILE_CODE, rgb(0xD9A452))
        }
        "sql" | "db" | "sqlite" => (
            icons::FILE_CODE,
            rgb(if warm_obsidian { 0xC49E72 } else { 0xC988E8 }),
        ),
        "md" | "mdx" | "txt" | "rst" => (
            icons::FILE,
            rgb(if warm_obsidian { 0xC9B496 } else { 0x7FB6D9 }),
        ),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "ico" | "bmp" => (
            icons::FILE_MEDIA,
            rgb(if warm_obsidian { 0xB89B78 } else { 0xB88AE8 }),
        ),
        "lock" | "sum" | "log" => (icons::FILE, theme::ink_muted()),
        _ => (icons::FILE, theme::ink_secondary()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool) -> FileEntry {
        FileEntry {
            name: name.into(),
            is_dir,
            size: if is_dir { 0 } else { 42 },
            mod_time: 0,
            mode: String::new(),
        }
    }

    #[test]
    fn flattens_nested_vscode_tree_with_sorting_and_collapse() {
        let mut tree = FileTreeState::default();
        tree.apply_root_listing(
            "srv1",
            FileListing {
                path: "/srv/workspace".into(),
                parent: "/srv".into(),
                entries: vec![
                    entry("README.md", false),
                    entry("web", true),
                    entry("backend", true),
                    entry("app.rs", false),
                ],
            },
        );
        assert_eq!(tree.root_display_name(), "WORKSPACE");

        // Folders first (alphabetical), then files (alphabetical).
        let rows = tree.visible_rows();
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["backend", "web", "app.rs", "README.md"]);

        // Expand `backend` -> asks caller to fetch because uncached.
        assert!(tree.toggle_dir("/srv/workspace/backend"));
        assert!(tree.loading.contains("/srv/workspace/backend"));

        tree.apply_child_listing(FileListing {
            path: "/srv/workspace/backend".into(),
            parent: "/srv/workspace".into(),
            entries: vec![entry("main.go", false), entry("api", true)],
        });
        let rows2 = tree.visible_rows();
        assert_eq!(rows2[0].name, "backend");
        assert_eq!(rows2[0].depth, 0);
        assert!(rows2[0].is_expanded);
        assert_eq!(rows2[1].name, "api");
        assert_eq!(rows2[1].depth, 1);
        assert_eq!(rows2[2].name, "main.go");
        assert_eq!(rows2[2].depth, 1);
        assert_eq!(rows2[3].name, "web");
        assert_eq!(rows2[3].depth, 0);

        // Collapse all returns to top level immediately while preserving cache.
        tree.collapse_all();
        assert_eq!(tree.visible_rows().len(), 4);
        assert!(!tree.toggle_dir("/srv/workspace/backend")); // already cached!
        assert_eq!(tree.visible_rows().len(), 6);
    }

    #[test]
    fn selected_target_dir_resolves_folder_file_and_fallback() {
        let mut tree = FileTreeState::default();
        tree.apply_root_listing(
            "srv1",
            FileListing {
                path: "/srv/workspace".into(),
                parent: "/srv".into(),
                entries: vec![entry("src", true), entry("Cargo.toml", false)],
            },
        );
        assert_eq!(tree.selected_target_dir("/srv/workspace"), "/srv/workspace");

        // Selected unexpanded folder returns folder itself.
        tree.selected = Some("/srv/workspace/src".into());
        assert_eq!(
            tree.selected_target_dir("/srv/workspace"),
            "/srv/workspace/src"
        );

        // Selected cached folder returns folder itself.
        tree.apply_child_listing(FileListing {
            path: "/srv/workspace/src".into(),
            parent: "/srv/workspace".into(),
            entries: vec![entry("main.rs", false)],
        });
        assert_eq!(
            tree.selected_target_dir("/srv/workspace"),
            "/srv/workspace/src"
        );

        // Selected file returns its parent directory.
        tree.selected = Some("/srv/workspace/src/main.rs".into());
        assert_eq!(
            tree.selected_target_dir("/srv/workspace"),
            "/srv/workspace/src"
        );

        tree.selected = Some("/srv/workspace/Cargo.toml".into());
        assert_eq!(tree.selected_target_dir("/fallback"), "/srv/workspace");
    }

    #[test]
    fn root_crumbs_prepends_clickable_ellipsis_when_truncated() {
        let mut tree = FileTreeState::default();
        tree.root_path = "/a/b/c/d".into();
        assert_eq!(
            tree.root_crumbs(),
            vec![
                ("a".into(), "/a".into()),
                ("b".into(), "/a/b".into()),
                ("c".into(), "/a/b/c".into()),
                ("d".into(), "/a/b/c/d".into()),
            ]
        );

        tree.root_path = "/a/b/c/d/e/f".into();
        assert_eq!(
            tree.root_crumbs(),
            vec![
                ("…".into(), "/a/b".into()),
                ("c".into(), "/a/b/c".into()),
                ("d".into(), "/a/b/c/d".into()),
                ("e".into(), "/a/b/c/d/e".into()),
                ("f".into(), "/a/b/c/d/e/f".into()),
            ]
        );
    }

    #[test]
    fn warm_obsidian_file_icons_avoid_raw_blue() {
        for sample in ["main.go", "app.ts", "index.tsx", "core.cpp", "README.md", "schema.sql", "hero.png"] {
            let (_, warm_color) =
                file_icon_and_color_for_theme(sample, false, false, theme::ThemeId::WarmObsidian);
            let (_, dark_color) =
                file_icon_and_color_for_theme(sample, false, false, theme::ThemeId::DarkModern);
            assert_ne!(
                warm_color, dark_color,
                "{sample} should use warm substitution under WarmObsidian"
            );
            assert!(
                warm_color.b <= warm_color.g && warm_color.b <= warm_color.r.max(warm_color.g),
                "{sample} color under WarmObsidian must not be blue-dominant: {warm_color:?}"
            );
        }
    }

    #[test]
    fn prune_deleted_path_clears_selected_and_descendants() {
        let mut tree = FileTreeState::default();
        tree.root_path = "/srv".into();
        tree.children.insert(
            "/srv".into(),
            vec![entry("docs", true), entry("keep.txt", false)],
        );
        tree.children
            .insert("/srv/docs".into(), vec![entry("a.md", false)]);
        tree.expanded.insert("/srv/docs".into());
        tree.selected = Some("/srv/docs/a.md".into());

        tree.prune_deleted_path("/srv/docs");

        assert_eq!(tree.selected, None);
        assert!(!tree.expanded.contains("/srv/docs"));
        assert!(!tree.children.contains_key("/srv/docs"));
        let root_names: Vec<&str> = tree.children["/srv"]
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(root_names, vec!["keep.txt"]);
    }

    #[test]
    fn apply_root_listing_if_changed_skips_repaint_when_unchanged_and_updates_when_files_appear() {
        let mut tree = FileTreeState::default();
        // Initial load of a freshly created empty directory.
        assert!(tree.apply_root_listing_if_changed(
            "srv",
            FileListing {
                path: "/niggerpenis".into(),
                parent: "/".into(),
                entries: vec![],
            },
        ));
        assert!(tree.visible_rows().is_empty());
        let rev0 = tree.revision;
        let anim0 = tree.anim_seq;

        // Identical poll returns false and bumps neither revision nor anim_seq.
        assert!(!tree.apply_root_listing_if_changed(
            "srv",
            FileListing {
                path: "/niggerpenis".into(),
                parent: "/".into(),
                entries: vec![],
            },
        ));
        assert_eq!(tree.revision, rev0);
        assert_eq!(tree.anim_seq, anim0);

        // Agent creates files in the directory -> returns true, populates rows, keeps anim_seq stable.
        assert!(tree.apply_root_listing_if_changed(
            "srv",
            FileListing {
                path: "/niggerpenis".into(),
                parent: "/".into(),
                entries: vec![entry("HANDOFF_PROMPT.md", false), entry("graft", true)],
            },
        ));
        assert_ne!(tree.revision, rev0);
        assert_eq!(tree.anim_seq, anim0);
        let names: Vec<String> = tree.visible_rows().into_iter().map(|r| r.name).collect();
        assert_eq!(names, vec!["graft", "HANDOFF_PROMPT.md"]);

        // Subsequent identical poll returns false (zero idle repaints).
        assert!(!tree.apply_root_listing_if_changed(
            "srv",
            FileListing {
                path: "/niggerpenis".into(),
                parent: "/".into(),
                entries: vec![entry("graft", true), entry("HANDOFF_PROMPT.md", false)],
            },
        ));
    }

    #[test]
    fn apply_child_listing_if_changed_prunes_deleted_expanded_subdirs() {
        let mut tree = FileTreeState::default();
        tree.apply_root_listing(
            "srv",
            FileListing {
                path: "/proj".into(),
                parent: "/".into(),
                entries: vec![entry("sub", true)],
            },
        );
        tree.toggle_dir("/proj/sub");
        assert!(tree.apply_child_listing_if_changed(FileListing {
            path: "/proj/sub".into(),
            parent: "/proj".into(),
            entries: vec![entry("a.rs", false)],
        }));
        assert!(!tree.apply_child_listing_if_changed(FileListing {
            path: "/proj/sub".into(),
            parent: "/proj".into(),
            entries: vec![entry("a.rs", false)],
        }));

        // Remote agent deletes `sub` -> root refresh prunes stale expanded state.
        assert!(tree.apply_root_listing_if_changed(
            "srv",
            FileListing {
                path: "/proj".into(),
                parent: "/".into(),
                entries: vec![entry("README.md", false)],
            },
        ));
        assert!(!tree.expanded.contains("/proj/sub"));
        assert!(!tree.children.contains_key("/proj/sub"));
    }
}
